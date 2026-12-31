// rustc --edition=2021 main.rs -o gaucho-cache
// gaucho-cache KIT [-O3] [--dep NAME=DIR[,DEP...]] [--app MAIN.rt[,DEP...] -o app]
// KIT is the mac-v2 directory. RATTLE_CACHE selects a separate writable cache.
use std::collections::BTreeSet;
use std::{
    env, fs, io,
    os::unix::{ffi::OsStrExt, fs::DirBuilderExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const STD: &str = "core,os,access,global,alloc,heap,std";
// mac-v2 keys start with the SHA256 of the original helper. Freeze this
// format identifier so upgrading the launcher doesn't discard shipped objects.
const FORMAT: &str = "ce0f577affe0c43d49f93a73b5e16af873dd558b3cd149b9a644f77747d305ec";
extern "C" {
    fn CC_SHA256(data: *const u8, len: u32, out: *mut u8) -> *mut u8;
}
fn hash(data: &[u8]) -> Result<[u8; 32]> {
    let mut bytes = [0; 32];
    // CommonCrypto reads exactly len bytes and writes a 32-byte digest.
    unsafe {
        CC_SHA256(data.as_ptr(), data.len().try_into()?, bytes.as_mut_ptr());
    }
    Ok(bytes)
}
fn files(dir: &Path, local: bool, out: &mut Vec<PathBuf>) -> Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        if e.file_type()?.is_symlink() {
            if local {
                return Err(format!("symlink in dependency: {}", p.display()).into());
            }
            if p.is_dir() {
                continue;
            }
        }
        if p.is_dir() {
            files(&p, local, out)?
        } else if p.is_file() {
            out.push(p)
        }
    }
    Ok(())
}
fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd.stdout(Stdio::inherit()).status()?;
    if !status.success() {
        return Err(format!("{cmd:?} failed: {status}").into());
    }
    Ok(())
}
struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn private_stage() -> Result<Stage> {
    let dir = env::current_dir()?
        .join(env::temp_dir())
        .join(format!("gaucho-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    Ok(Stage(dir))
}
fn build(
    compiler: &Path,
    dest: &Path,
    name: &str,
    src: &Path,
    below: &[PathBuf],
    flags: &[&str],
) -> Result<()> {
    let tmp = dest.with_extension(format!("tmp-{}", std::process::id()));
    fs::create_dir(&tmp)?;
    let stage = Stage(tmp);
    for (step, ext) in [("interface", "rti"), ("bodies", "rtb"), ("object", "rts")] {
        let mut cmd = Command::new(compiler);
        cmd.current_dir(&stage.0).args([
            step,
            "--library-crates",
            STD,
            "--crate-name",
            name,
            "--output",
            &format!("{name}.{ext}"),
        ]);
        if step == "object" {
            cmd.args(flags)
                .arg(format!("{name}.rtb"))
                .args(below.iter().map(|p| p.with_extension("rtg")));
        } else {
            if step == "interface" {
                cmd.arg("--codegen-output").arg(format!("{name}.rtc"));
            } else {
                cmd.arg("--export-output").arg(format!("{name}.rtg"));
            }
            for (option, suffix) in [("--interface", "rti"), ("--codegen-interface", "rtc")] {
                for base in below {
                    cmd.arg(option).arg(base.with_extension(suffix));
                }
            }
            cmd.arg(src.join("lib.rt"));
        }
        use std::os::fd::AsFd;
        cmd.stdout(io::stderr().as_fd().try_clone_to_owned()?);
        if !cmd.status()?.success() {
            return Err(format!("{step} failed for {name}").into());
        }
    }
    if let Err(e) = fs::rename(&stage.0, dest) {
        if !dest.is_dir() {
            return Err(e.into());
        }
    }
    Ok(())
}
// macOS treats a name ending in .app as an application bundle and kills a
// plain executable under it at launch, so such names are refused up front.
fn plain_name(out: &str) -> Result<()> {
    let last = out.trim_end_matches('/').rsplit('/').next().unwrap_or(out);
    if last.to_ascii_lowercase().ends_with(".app") {
        return Err(format!(
            "{out}: macOS stops a program whose name ends in .app at launch, \
             because it expects an application bundle there; choose a name without .app"
        )
        .into());
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mut first = args
        .next()
        .ok_or("expected run, build, check, lsp, package or mac-v2 directory")?;
    let native = matches!(
        first.as_str(),
        "run" | "build" | "check" | "lsp" | "package"
    );
    let kit = if native {
        env::current_exe()?
            .parent()
            .ok_or("missing command directory")?
            .to_owned()
    } else {
        PathBuf::from(&first).canonicalize()?
    };
    if first == "lsp" {
        use std::os::unix::process::CommandExt;
        if args.next().is_some() {
            return Err("expected gaucho lsp".into());
        }
        // In the order programs are checked with; the server leaves out what a program does not need.
        let library = kit.join("rattle-aarch64-macos/library/gaucho");
        return Err(Command::new(kit.join("gaucho-lsp"))
            .env_clear()
            .args(
                [
                    "prelude.rz",
                    "concurrent.rz",
                    "host.gh",
                    "integers.gh",
                    "text.gh",
                ]
                .map(|name| library.join(name)),
            )
            .exec()
            .into());
    }
    // It reads the package, its lock and local Git objects itself, and sees no settings.
    let package = |stage: &Stage| {
        let mut cmd = Command::new(kit.join("gaucho-package"));
        cmd.env_clear()
            .arg(kit.join("rattle-aarch64-macos/library/gaucho/prelude.rz"))
            .arg(&stage.0);
        cmd
    };
    let packaged = first == "package";
    if packaged {
        let action = args.next().unwrap_or_default();
        if action != "run" && action != "build" {
            let stage = private_stage()?;
            let status = package(&stage).arg(action).args(args).status()?;
            drop(stage);
            std::process::exit(status.code().unwrap_or(1));
        }
        first = action;
    }
    let compiler = kit.join("rattle-aarch64-macos/rattle");
    if native {
        let mut file = args.next().ok_or("expected a .gh file")?;
        if !file.ends_with(".gh") || file.contains(',') || file.starts_with('-') {
            return Err("expected a Gaucho .gh path without commas".into());
        }
        let output = match (first.as_str(), args.next().as_deref()) {
            ("build", Some("-o")) => args.next().ok_or("missing output")?,
            (_, None) => String::from("app"),
            _ => {
                return Err("expected gaucho run|check FILE.gh or build FILE.gh [-o OUTPUT]".into())
            }
        };
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        plain_name(&output)?;
        let mut dir = env::current_dir()?;
        let output = dir.join(output);
        if first == "build" && output.symlink_metadata().is_ok() {
            return Err("output already exists".into());
        }
        // A program of the package is first written out whole, with its locked dependencies.
        let stage = private_stage()?;
        if packaged {
            let said = package(&stage)
                .args(["write", &file])
                .stderr(Stdio::inherit())
                .output()?;
            if !said.status.success() {
                drop(stage);
                std::process::exit(said.status.code().unwrap_or(1));
            }
            // A bare name in its folder, its modules beside it: the built bytes do not name the folder.
            file = String::from_utf8(said.stdout)?.trim_end().into();
            dir = stage.0.join("program");
        }
        let mut check = Command::new(&compiler);
        check.current_dir(&dir).arg("check").arg(&file);
        if first == "check" {
            return run(&mut check);
        }
        if !check.stdout(Stdio::null()).status()?.success() {
            return Err("Gaucho rejected this program".into());
        }
        let path = if first == "run" {
            stage.0.join("app")
        } else {
            output
        };
        // Only a successful lower with no output selects the direct .gh loader.
        let source = stage.0.join("main.rt");
        if !Command::new(&compiler)
            .current_dir(&dir)
            .arg("lower")
            .arg(&file)
            .arg("-o")
            .arg(&source)
            .stdout(Stdio::null())
            .status()?
            .success()
        {
            return Err("Gaucho could not lower this program".into());
        }
        // Keep temporary paths out of embedded source locations.
        let lowered = source.try_exists()?;
        let (main, cwd) = if lowered {
            ("main.rt".into(), Some(stage.0.as_path()))
        } else {
            (file, Some(dir.as_path()))
        };
        compile(
            &kit,
            &compiler,
            cwd,
            lowered.then(|| "-O3".to_owned()).into_iter().chain([
                "--app".into(),
                main,
                "-o".into(),
                path.to_str().ok_or("non-UTF8 output")?.into(),
            ]),
        )?;
        if first == "run" {
            run(Command::new(&path).env_clear())?;
        }
        return Ok(());
    }
    compile(&kit, &compiler, None, args)
}

fn compile(
    kit: &Path,
    compiler: &Path,
    app_dir: Option<&Path>,
    mut args: impl Iterator<Item = String>,
) -> Result<()> {
    let root = env::var_os("RATTLE_CACHE")
        .map(PathBuf::from)
        .unwrap_or(kit.join("cache"))
        .join("rattle-mac");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&root)?;
    let root = root.canonicalize()?;
    let mut flags = vec![];
    let mut out = "app".to_owned();
    let mut app = None;
    let mut specs = vec![];
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-O3" => flags = vec!["-O3"],
            "--app" => app = Some(args.next().ok_or("missing main")?),
            "-o" => out = args.next().ok_or("missing output")?,
            "--dep" => specs.push(args.next().ok_or("missing dependency")?),
            _ => return Err(format!("unknown argument {arg}").into()),
        }
    }
    plain_name(&out)?;
    let mut seed = (0..64)
        .step_by(2)
        .map(|i| u8::from_str_radix(&FORMAT[i..i + 2], 16).unwrap())
        .collect::<Vec<_>>();
    seed.extend(hash(&fs::read(compiler)?)?);
    seed.extend(format!("{flags:?}").bytes());
    let std: Vec<_> = STD.split(',').collect();
    let mut crates = vec![];
    for (i, &name) in std.iter().enumerate() {
        crates.push((
            name,
            kit.join("rattle-aarch64-macos/library")
                .join(name)
                .join("src"),
            std[..i].to_vec(),
        ));
    }
    for spec in &specs {
        let (name, value) = spec.split_once('=').ok_or("expected NAME=DIR")?;
        if name.is_empty()
            || !name
                .bytes()
                .enumerate()
                .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || i > 0 && b.is_ascii_digit())
            || crates.iter().any(|c| c.0 == name)
        {
            return Err(format!("invalid or duplicate crate {name}").into());
        }
        let mut parts = value.split(',');
        let src = Path::new(parts.next().unwrap()).canonicalize()?;
        if root.starts_with(&src) {
            return Err("keep cache outside dependency".into());
        }
        let mut deps = std.clone();
        for d in parts {
            if std.contains(&d) || !crates.iter().any(|c| c.0 == d) {
                return Err(format!("invalid dependency {d}").into());
            }
            deps.push(d);
        }
        crates.push((name, src, deps));
    }
    let mut bases: Vec<(&str, PathBuf, BTreeSet<&str>)> = vec![];
    let mut inputs = vec![];
    for (name, src, deps) in crates {
        if !src.join("lib.rt").is_file() {
            return Err(format!("missing {src:?}/lib.rt").into());
        }
        let mut closure: BTreeSet<_> = deps.iter().copied().collect();
        for (d, _, transitive) in bases.iter().rev() {
            if closure.contains(d) {
                closure.extend(transitive);
            }
        }
        let below: Vec<_> = bases
            .iter()
            .filter(|b| closure.contains(b.0))
            .map(|b| b.1.clone())
            .collect();
        let ids: Vec<_> = below
            .iter()
            .map(|p| p.parent().unwrap().file_name().unwrap())
            .collect();
        let mut key = seed.clone();
        key.extend(format!("[{name:?}, {deps:?}, {ids:?}]").bytes());
        let mut paths = vec![];
        files(&src, !std.contains(&name), &mut paths)?;
        paths.sort();
        for p in paths {
            key.extend(p.strip_prefix(&src)?.as_os_str().as_bytes());
            key.push(0);
            key.extend(hash(&fs::read(p)?)?);
        }
        let hex: String = hash(&key)?.iter().map(|b| format!("{b:02x}")).collect();
        let dest = root.join(format!("{name}-{hex}"));
        if !dest.exists() {
            build(compiler, &dest, name, &src, &below, &flags)?;
        }
        let base = dest.join(name);
        for ext in ["rti", "rtc", "rtg", "rts"] {
            if !base.with_extension(ext).is_file() {
                return Err(format!("incomplete cache {dest:?}").into());
            }
        }
        let mut input = format!("{name}={}.rti", base.to_str().ok_or("non-UTF8 cache path")?);
        for d in deps {
            input.push(',');
            input.push_str(d);
        }
        inputs.push(input);
        bases.push((name, base, closure));
    }
    if let Some(spec) = app {
        let mut parts = spec.split(',');
        let mut main = format!("app={},core,std", parts.next().unwrap());
        if bases.iter().any(|b| b.0 == "app") {
            return Err("app is reserved".into());
        }
        for d in parts {
            if std.contains(&d) || !bases.iter().any(|b| b.0 == d) {
                return Err(format!("invalid app dependency {d}").into());
            }
            main.push(',');
            main.push_str(d);
        }
        let mut cmd = Command::new(compiler);
        if let Some(dir) = app_dir {
            cmd.current_dir(dir);
        }
        run(cmd
            .args(["build", "--unproved"])
            .args(flags)
            .args([
                "--target",
                "aarch64-macos",
                "--crate-name",
                "app",
                "--output",
                &out,
                "--library-crates",
                STD,
            ])
            .args(inputs)
            .arg(main))?;
    } else {
        println!("{inputs:?}");
    }
    Ok(())
}
