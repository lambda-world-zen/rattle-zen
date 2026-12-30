// The receiver's own grant table (lang/remote/grants) over the same trace as grants.gh, same answers.
use grants::Grants;
use protocol::{digest, Call, Grant, Ty, Value};
use std::sync::{atomic::{AtomicU64, Ordering::SeqCst}, Arc};
fn object(n: &str) -> Arc<[u8]> { n.repeat(n.parse::<usize>().unwrap() * 9 + 5).into_bytes().into() }
fn main() {
    let clock = AtomicU64::new(0);
    let g = Grants::new(|| clock.load(SeqCst), 4, 8);
    for row in std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap().lines() {
        let w: Vec<&str> = row.split_whitespace().collect();
        let n = |i: usize| w[i].parse::<u64>().unwrap();
        clock.store(n(1), SeqCst);
        let peer = [n(2) as u8; 32];
        let key = || (peer, [n(3) as u8; 16]);
        let said = match w[0] {
            "allow" => { g.allow(peer, object(w[3]), n(4), n(5)); "ok".into() }
            "revoke" => { g.revoke(peer, digest(&object(w[3]))); "ok".into() }
            "close" => { g.close(key()); "ok".into() }
            "admit" => {
                let grants = w[5..].chunks(3).map(|c| Grant { kind: 1, object: digest(&object(c[0])), max_bytes: c[1].parse().unwrap(), ms: c[2].parse().unwrap() }).collect();
                let call = Call { id: key().1, root: [0; 32], signature: [0; 32], remaining_ms: n(4), grants, ty: Ty::Unit, input: Value::Unit };
                g.admit(peer, &call).map_or_else(|e| format!("{e:?}"), |_| "ok".into())
            }
            "issue" => g.issue(key()).map_or_else(|e| format!("{e:?}"), |hs| hs.iter().fold("ok".to_string(), |s, h| format!("{s} {}:{}:{}:{}", h.id, h.size, h.max_bytes, h.until))),
            "read" => g.read(key(), n(4), n(5), n(6) as usize).map_or_else(|e| format!("{e:?}"), |b| format!("ok {}", String::from_utf8(b).unwrap())),
            _ => "bad row".into(),
        };
        let (calls, live) = g.open();
        println!("{said} {calls}/{live}");
    }
}
