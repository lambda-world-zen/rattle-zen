// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

// gaucho-remote: paired Gaucho Remote peers over TCP.
//   gaucho-remote init HOME                      a fresh peer id, printed
//   gaucho-remote pair HOME HOME                 pair two local peers with a fresh shared key
//   gaucho-remote serve HOME ADDRESS KIT [N]     receive calls; writes the bound address to HOME/address;
//                                                stops after N connections when N is given
//   gaucho-remote call HOME ADDRESS PEER FILE.gh[,FILE.gh...] ENTRY INPUT...
//                                                call ENTRY of those sources on PEER (an id, in hex);
//                                                one OBJECT:BYTES:MS before INPUT for each read it takes
//     --within MS                                before HOME: stop it after MS (60000 at most, the default)
//     --cancel-after MS                          before HOME: change your mind after MS
//                                                ending this command (Ctrl-C) stops the call too, after a while
//   gaucho-remote allow HOME PEER FILE BYTES MS  let PEER read this copy of FILE: at most BYTES in a call,
//                                                for MS from when its program starts; prints OBJECT
//   gaucho-remote revoke HOME PEER OBJECT        take it back, from a running program too
//   gaucho-remote run HOME ADDRESS PEER KIT PROGRAM.gh FILE.gh[,FILE.gh...] ENTRY
//                                                build PROGRAM.gh with KIT and run it, its ENTRY being the
//                                                ENTRY of those sources on PEER (remote/source.rs); takes
//                                                --within MS before HOME, for each call it makes
#![allow(dead_code)]
mod bindings;
mod capture;
mod check;
mod identity;
mod linked;
mod lower;
mod optimise;
mod remote;
mod specialise;
mod syntax;

use remote::auth::{self, Keys};
use remote::caller::{Link, QUIET_AFTER};
use remote::peer::{self, Receiver, Times};
use remote::policy::{self, Policy};
use remote::program::{self, Builder};
use remote::sealed;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

fn run() -> Result<(), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let limits = protocol::Limits::default();
    match a.iter().map(|s| s.as_str()).collect::<Vec<_>>().as_slice() {
        ["init", home] => {
            println!("{}", protocol::hex(&Keys::init(Path::new(home))?));
            Ok(())
        }
        ["pair", x, y] => Keys::pair(Path::new(x), Path::new(y)),
        ["allow", home, peer_id, file, bytes, ms] => {
            let peer = auth::unhex(peer_id).ok_or("PEER must be 64 hexadecimal digits")?;
            let content = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let number = |w: &str| w.parse::<u64>().map_err(|_| format!("{w} is not a number"));
            println!("{}", protocol::hex(&policy::allow(&Path::new(home).join("allow"), &peer, &content, number(bytes)?, number(ms)?)?));
            Ok(())
        }
        ["revoke", home, peer_id, object] => {
            let id = |w: &str| auth::unhex(w).ok_or("PEER and OBJECT must be 64 hexadecimal digits");
            policy::revoke(&Path::new(home).join("allow"), &id(peer_id)?, &id(object)?)
        }
        ["serve", home, address, kit, rest @ ..] => {
            let home = Path::new(home);
            let keys = Keys::load(home)?;
            let limit: Option<usize> = match rest {
                [] => None,
                [n] => Some(n.parse().map_err(|_| "N must be a number")?),
                _ => return Err("usage: gaucho-remote serve HOME ADDRESS KIT [N]".into()),
            };
            let builder = Builder::new(Path::new(kit), &home.join("cache"))?;
            let policy = Policy::new(&home.join("allow"));
            let receiver = Receiver::new(home.join("objects"), builder, policy, sealed::Limits::default(), Times::default())?;
            let listener = TcpListener::bind(address).map_err(|e| e.to_string())?;
            let bound = listener.local_addr().map_err(|e| e.to_string())?;
            std::fs::write(home.join("address"), format!("{bound}\n")).map_err(|e| e.to_string())?;
            eprintln!("receiving on {bound} as {}", &protocol::hex(&keys.me)[..16]);
            let mut open = Vec::new();
            for stream in listener.incoming().take(limit.unwrap_or(usize::MAX)) {
                let stream = stream.map_err(|e| e.to_string())?;
                open.retain(|t: &std::thread::JoinHandle<()>| !t.is_finished());
                if open.len() >= 64 {
                    eprintln!("connection refused: 64 are open");
                    continue;
                }
                let (receiver, keys) = (receiver.clone(), keys.clone());
                open.push(std::thread::spawn(move || {
                    let hello = auth::Duplex::quiet(&stream, Duration::from_secs(5)).map_err(|e| e.to_string());
                    let s = match hello.and_then(|_| auth::accept(stream, &keys, limits)) {
                        Ok(s) => s,
                        Err(e) => return eprintln!("connection refused: {e}"),
                    };
                    let who = protocol::hex(&s.peer)[..16].to_string();
                    let name = who.clone();
                    let log = move |c: &protocol::Call, d: &peer::Served| {
                        let how = if d.built { "built" } else { "cached" };
                        let what = match &d.outcome {
                            protocol::Outcome::Ok(_, v) => peer::show(v),
                            o => format!("{o:?}"),
                        };
                        let call = format!("call #{} from {name}", &protocol::hex(&c.root)[..16]);
                        for n in &d.notes {
                            eprintln!("{call} says {n:?}");
                        }
                        eprintln!("{call}: {} objects fetched, {how}, {what}", d.fetched);
                    };
                    if let Err(e) = receiver.serve(s, Arc::new(log)) {
                        eprintln!("session with {who} ended: {e}");
                    }
                }));
            }
            for t in open {
                let _ = t.join();
            }
            // Calls whose caller is gone still end properly.
            while receiver.live() > 0 {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(())
        }
        ["run", rest @ ..] => {
            let (within, rest) = match rest {
                ["--within", ms, more @ ..] => (ms.parse::<u64>().map_err(|_| "--within takes milliseconds")?, more),
                _ => (limits.max_ms, rest),
            };
            let [home, address, peer_id, kit, local, files, entry] = rest else {
                return Err("usage: gaucho-remote run [--within MS] HOME ADDRESS PEER KIT PROGRAM.gh FILES ENTRY".into());
            };
            let mut texts = Vec::new();
            for f in files.split(',') {
                texts.push(std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?);
            }
            let program = program::publish(&texts, entry)?;
            if program.shape.reads > 0 {
                return Err(format!("{entry} reads granted objects; a program can't hand it grants yet"));
            }
            let text = std::fs::read_to_string(local).map_err(|e| format!("{local}: {e}"))?;
            let code = remote::source::client(&text, entry, &program.signature).map_err(|e| format!("{local}: {e}"))?;
            let builder = Builder::new(Path::new(kit), &Path::new(home).join("cache"))?;
            let app = remote::source::build(&builder, &code)?;
            let link = dial(home, address, peer_id)?;
            let code = remote::source::run(&app, entry, link, Arc::new(program), within)?;
            std::process::exit(code)
        }
        ["call", rest @ ..] => {
            let (mut within, mut cancel, mut rest) = (limits.max_ms, None, rest);
            while let [flag @ ("--within" | "--cancel-after"), ms, more @ ..] = rest {
                let ms = ms.parse::<u64>().map_err(|_| format!("{flag} takes milliseconds"))?;
                if *flag == "--within" { within = ms } else { cancel = Some(ms) }
                rest = more;
            }
            let [home, address, peer_id, files, entry, words @ ..] = rest else {
                return Err("usage: gaucho-remote call [--within MS] [--cancel-after MS] HOME ADDRESS PEER FILES ENTRY INPUT...".into());
            };
            let mut texts = Vec::new();
            for f in files.split(',') {
                texts.push(std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?);
            }
            let program = program::publish(&texts, entry)?;
            if words.len() < program.shape.reads {
                return Err(format!("{entry} reads {} objects: give OBJECT:BYTES:MS for each, then its input", program.shape.reads));
            }
            let (granted, words) = words.split_at(program.shape.reads);
            let granted = granted.iter().map(|w| peer::grant(w)).collect::<Result<Vec<_>, _>>()?;
            let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
            let input = peer::input(&program.signature.input, &words)?;
            let program = Arc::new(program);
            let link = dial(home, address, peer_id)?;
            let fiber = link.start(program.clone(), granted, input, within)?;
            let called = std::thread::scope(|sc| {
                let ended = std::sync::mpsc::channel::<()>();
                if let Some(ms) = cancel {
                    let fiber = &fiber;
                    sc.spawn(move || {
                        if ended.1.recv_timeout(Duration::from_millis(ms)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                            fiber.cancel();
                        }
                    });
                }
                let called = fiber.join();
                drop(ended.0);
                called
            })?;
            eprintln!("{entry} #{}: {} objects sent", &protocol::hex(&program.root)[..16], called.sent);
            match called.outcome {
                protocol::Outcome::Ok(_, v) => {
                    println!("{}", peer::show(&v));
                    Ok(())
                }
                o => Err(format!("{o:?}")),
            }
        }
        _ => Err("usage: gaucho-remote init|pair|allow|revoke|serve|call ... (see the head of remote/main.rs)".into()),
    }
}

/// An authenticated link to PEER at ADDRESS, opened again whenever the connection is lost.
fn dial(home: &str, address: &str, peer_id: &str) -> Result<Link<TcpStream>, String> {
    let limits = protocol::Limits::default();
    let keys = Keys::load(Path::new(home))?;
    let receiver = auth::unhex(peer_id).ok_or("PEER must be 64 hexadecimal digits")?;
    let address = address.to_string();
    Link::open(move || {
        let mut found = std::net::ToSocketAddrs::to_socket_addrs(&address).map_err(|e| e.to_string())?;
        let to = found.next().ok_or("the address names no place")?;
        let stream = TcpStream::connect_timeout(&to, QUIET_AFTER).map_err(|e| e.to_string())?;
        auth::Duplex::quiet(&stream, QUIET_AFTER).map_err(|e| e.to_string())?;
        auth::connect(stream, &keys, &receiver, limits)
    })
}

fn main() {
    sealed::enter_if_asked();
    if let Err(e) = run() {
        eprintln!("gaucho-remote: {e}");
        std::process::exit(1);
    }
}
