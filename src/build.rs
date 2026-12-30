//! The build driver: front end, C generation, the system C compiler and the linker.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::codegen::{self, CgOptions};
use crate::diag::{Diagnostics, SourceMap};
use crate::paths;
use crate::pkg::manifest::{BuildTarget, Manifest, OptLevel, Profile};
use crate::pkg::{self, sha256};
use crate::sema::{self, Target, load::Root};
use crate::term::Term;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Executable,
    StaticLib,
    SharedLib,
    Test,
}

#[derive(Clone, Debug)]
pub struct Request {
    /// A project directory (with `vanta.toml`) or a single `.va` file.
    pub path: PathBuf,
    pub profile: Profile,
    pub target: BuildTarget,
    pub kind: Kind,
    pub offline: bool,
    pub locked: bool,
    pub cc: Option<String>,
    /// Keep the generated C next to the artifact.
    pub emit_c: bool,
    /// Only check; do not generate code.
    pub check_only: bool,
}

pub struct Outcome {
    pub artifact: Option<PathBuf>,
    pub tests: Vec<String>,
    pub diagnostics: Diagnostics,
    pub sources: SourceMap,
    pub name: String,
    pub target_name: String,
    /// Steps that ran, with their durations in seconds, for status output.
    pub up_to_date: bool,
    pub c_lines: usize,
    pub modules: usize,
    pub functions: usize,
}

#[derive(Debug)]
pub enum BuildError {
    /// Errors were reported through diagnostics.
    Diagnostics(Box<Outcome>),
    Package(pkg::PkgError),
    Message(String, Option<String>),
}

impl From<pkg::PkgError> for BuildError {
    fn from(e: pkg::PkgError) -> Self {
        BuildError::Package(e)
    }
}

impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Outcome({:?})", self.artifact)
    }
}

fn fail(msg: impl Into<String>, help: Option<&str>) -> BuildError {
    BuildError::Message(msg.into(), help.map(|s| s.to_string()))
}

/// The resolved target: operating system, architecture and whether it is freestanding.
pub fn target_parts(t: BuildTarget) -> (String, String, bool) {
    match t {
        BuildTarget::Native => (paths::host_os().into(), paths::host_arch().into(), false),
        BuildTarget::X86_64Linux => ("linux".into(), "x86_64".into(), false),
        BuildTarget::X86_64Windows => ("windows".into(), "x86_64".into(), false),
        BuildTarget::Aarch64Linux => ("linux".into(), "aarch64".into(), false),
        BuildTarget::Freestanding => ("none".into(), paths::host_arch().into(), true),
    }
}

pub fn target_name(t: BuildTarget) -> String {
    let (os, arch, free) = target_parts(t);
    if free { format!("{arch}-freestanding") } else { format!("{arch}-{os}") }
}

struct Project {
    name: String,
    roots: Vec<Root>,
    entry: PathBuf,
    package: String,
    out_dir: PathBuf,
    display_base: Option<PathBuf>,
    extra_entries: Vec<PathBuf>,
    link_libs: Vec<String>,
}

fn std_root() -> Root {
    Root { prefix: "std".into(), dir: paths::stdlib_dir(), package: "std".into(), entry: None }
}

fn project_for(req: &Request, term: &Term) -> Result<(Project, Option<Manifest>), BuildError> {
    let (os, _, _) = target_parts(req.target);
    if req.path.extension().is_some_and(|e| e == "va") && req.path.is_file() {
        let file = pkg::canonical(&req.path).unwrap_or(req.path.clone());
        let dir = file.parent().unwrap_or(Path::new(".")).to_path_buf();
        let name = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "main".into());
        let out_dir = dir.join("build");
        let roots = vec![std_root(), Root { prefix: String::new(), dir: dir.clone(), package: name.clone(), entry: None }];
        return Ok((
            Project {
                name: name.clone(),
                roots,
                entry: file,
                package: name,
                out_dir,
                display_base: std::env::current_dir().ok(),
                extra_entries: Vec::new(),
                link_libs: Vec::new(),
            },
            None,
        ));
    }
    if req.path.extension().is_some_and(|e| e == "va") {
        return Err(fail(format!("file `{}` not found", req.path.display()), None));
    }
    let manifest = Manifest::find(&req.path)?;
    let options =
        pkg::resolve::ResolveOptions { offline: req.offline, locked: req.locked, include_dev: req.kind == Kind::Test, target_os: os.clone(), update: None };
    let resolution = pkg::resolve::resolve(&manifest, &options, term)?;
    let package = manifest.package.name.clone();
    let src = manifest.dir.join("src");
    // A library's own modules are named the way its dependents see them:
    // `src/lib.va` is module `<name>` and `src/x.va` is `<name>.x`.
    let own_root = if manifest.is_lib() {
        let entry = src.join("lib.va");
        Root { prefix: pkg::module_name(&package), dir: src.clone(), package: package.clone(), entry: entry.is_file().then_some(entry) }
    } else {
        Root { prefix: String::new(), dir: src.clone(), package: package.clone(), entry: None }
    };
    let mut roots = vec![std_root(), own_root];
    let mut link_libs: Vec<String> = manifest.link_libraries(&os).to_vec();
    for dep in &resolution.packages {
        let dsrc = dep.dir.join("src");
        let entry = dsrc.join("lib.va");
        roots.push(Root { prefix: pkg::module_name(&dep.name), dir: dsrc, package: dep.name.clone(), entry: entry.is_file().then_some(entry) });
        link_libs.extend(dep.manifest.link_libraries(&os).iter().cloned());
    }
    let mut entry = manifest.entry_path();
    let mut extra = Vec::new();
    if req.kind == Kind::Test {
        // Tests are collected from the package sources and every `*_test.va` file in tests/.
        if let Ok(rd) = fs::read_dir(manifest.dir.join("tests")) {
            let mut files: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "va")).collect();
            files.sort();
            extra = files;
        }
        if manifest.is_lib() && !entry.is_file() {
            entry = src.join("lib.va");
        }
    }
    if !entry.is_file() {
        return Err(fail(format!("entry file `{}` does not exist", pkg::display_path(&entry)), Some("set `[build] entry` in vanta.toml, or create the file")));
    }
    let out_dir = manifest.output_dir();
    Ok((
        Project { name: package.clone(), roots, entry, package, out_dir, display_base: Some(manifest.dir.clone()), extra_entries: extra, link_libs },
        Some(manifest),
    ))
}

/// Runs a build. Diagnostics are returned for the caller to print.
pub fn build(req: &Request, term: &Term) -> Result<Outcome, BuildError> {
    let (project, manifest) = project_for(req, term)?;
    let (os, arch, freestanding) = target_parts(req.target);
    let is_test = req.kind == Kind::Test;
    let is_lib = matches!(req.kind, Kind::StaticLib | Kind::SharedLib);
    let target = Target { os: os.clone(), arch: arch.clone(), freestanding, debug: req.profile.debug, contracts: req.profile.contracts, test: is_test };
    let options = sema::Options {
        roots: project.roots.clone(),
        entry: project.entry.clone(),
        package: project.package.clone(),
        target,
        display_base: project.display_base.clone(),
        extra_entries: project.extra_entries.clone(),
        require_main: !is_test && !is_lib && !req.check_only && !freestanding,
    };
    let started = Instant::now();
    let (program, diagnostics, sources) = sema::analyze(&options);
    let tname = target_name(req.target);
    let mut outcome = Outcome {
        artifact: None,
        tests: Vec::new(),
        diagnostics,
        sources,
        name: project.name.clone(),
        target_name: tname.clone(),
        up_to_date: false,
        c_lines: 0,
        modules: 0,
        functions: 0,
    };
    let Some(mut program) = program else {
        return Err(BuildError::Diagnostics(Box::new(outcome)));
    };
    if outcome.diagnostics.has_errors() {
        return Err(BuildError::Diagnostics(Box::new(outcome)));
    }
    outcome.modules = program.modules.len();
    outcome.functions = program.funcs.iter().filter(|f| f.body.is_some()).count();
    term.verbose_status("Checked", &format!("{} modules in {}", outcome.modules, crate::term::format_duration(started.elapsed())));
    if req.check_only {
        return Ok(outcome);
    }
    let cg = CgOptions {
        debug: req.profile.debug,
        contracts: req.profile.contracts,
        line_directives: true,
        test: is_test,
        freestanding,
        library: is_lib,
        portable: false,
    };
    let out = codegen::generate(&mut program, &cg);
    outcome.tests = out.tests.clone();
    outcome.c_lines = out.c_source.lines().count();
    let mut link_libs = project.link_libs.clone();
    link_libs.extend(out.link_libs.iter().cloned());

    // Output layout: build/<target>/<profile>/
    let dir = project.out_dir.join(&tname).join(&req.profile.name);
    fs::create_dir_all(dir.join("obj")).map_err(|e| fail(format!("cannot create `{}`: {e}", dir.display()), None))?;
    let stem = if is_test { format!("{}-test", project.name) } else { project.name.clone() };
    let c_path = dir.join("obj").join(format!("{stem}.c"));
    let cc = find_cc(req, manifest.as_ref(), &os, &arch)?;
    let flags =
        compile_flags(&req.profile, &os, freestanding, is_lib && req.kind == Kind::SharedLib, !freestanding && req.kind != Kind::StaticLib && !cc.msvc_style);
    let rt_dir = paths::runtime_dir();
    let windows = os == "windows";
    let artifact = match req.kind {
        Kind::Executable | Kind::Test => dir.join(if windows { format!("{stem}.exe") } else { stem.clone() }),
        Kind::StaticLib => dir.join(if windows && cc.msvc_style { format!("{stem}.lib") } else { format!("lib{stem}.a") }),
        Kind::SharedLib => dir.join(if windows { format!("{stem}.dll") } else { format!("lib{stem}.so") }),
    };
    // Cache: the artifact is reused when the C source, flags, compiler and runtime are unchanged.
    let rt_src = fs::read(rt_dir.join("vanta_rt.c")).unwrap_or_default();
    let rt_hdr = fs::read(rt_dir.join("vanta_rt.h")).unwrap_or_default();
    let key_material = format!(
        "{}\n{}\n{}\n{}\n{:?}\n{}\n{}",
        cc.path,
        cc.version,
        flags.join(" "),
        link_libs.join(" "),
        req.kind,
        sha256::hex_digest(&rt_src),
        sha256::hex_digest(&rt_hdr)
    );
    let key = sha256::hex_digest(format!("{key_material}\n{}", out.c_source).as_bytes());
    let stamp = dir.join("obj").join(format!("{stem}.stamp"));
    if artifact.is_file() && fs::read_to_string(&stamp).ok().as_deref() == Some(key.as_str()) {
        outcome.up_to_date = true;
        outcome.artifact = Some(artifact);
        return Ok(outcome);
    }
    fs::write(&c_path, &out.c_source).map_err(|e| fail(format!("cannot write `{}`: {e}", c_path.display()), None))?;
    if freestanding {
        // The freestanding runtime is the header alone.
        let obj = dir.join("obj").join(format!("{stem}.o"));
        run_cc(&cc, &flags, &[c_path.to_string_lossy().to_string()], &["-c".into(), "-o".into(), obj.to_string_lossy().to_string()], &rt_dir, term)?;
        let a = dir.join(format!("{stem}.o"));
        fs::copy(&obj, &a).ok();
        fs::write(&stamp, &key).ok();
        outcome.artifact = Some(a);
        return Ok(outcome);
    }
    // Runtime object, cached separately.
    let rt_key = sha256::hex_digest(
        format!("{}\n{}\n{}\n{}\n{}", cc.path, cc.version, flags.join(" "), sha256::hex_digest(&rt_src), sha256::hex_digest(&rt_hdr)).as_bytes(),
    );
    let rt_obj = dir.join("obj").join(format!("vanta_rt-{}.o", &rt_key[..16]));
    let main_obj = dir.join("obj").join(format!("{stem}.o"));
    let rt_c = rt_dir.join("vanta_rt.c").to_string_lossy().to_string();
    // Compile the program and the runtime in parallel.
    let need_rt = !rt_obj.is_file();
    let (r1, r2) = std::thread::scope(|s| {
        let h = if need_rt {
            let (cc, flags, rt_dir, rt_obj) = (&cc, &flags, &rt_dir, &rt_obj);
            // Compile to a private name and rename, so concurrent builds never see a partial object.
            let tmp = rt_obj.with_extension(format!("o.{}.tmp", std::process::id()));
            Some(s.spawn(move || {
                run_cc(cc, flags, std::slice::from_ref(&rt_c), &["-c".into(), "-o".into(), tmp.to_string_lossy().to_string()], rt_dir, &Term::plain())?;
                if fs::rename(&tmp, rt_obj).is_err() {
                    let _ = fs::remove_file(&tmp);
                    if !rt_obj.is_file() {
                        return Err(fail(format!("cannot write `{}`", rt_obj.display()), None));
                    }
                }
                Ok(())
            }))
        } else {
            None
        };
        let r1 =
            run_cc(&cc, &flags, &[c_path.to_string_lossy().to_string()], &["-c".into(), "-o".into(), main_obj.to_string_lossy().to_string()], &rt_dir, term);
        let r2 = h.map(|h| h.join().unwrap_or_else(|_| Err(fail("the runtime compiler thread failed", None))));
        (r1, r2)
    });
    r1?;
    if let Some(r) = r2 {
        r?;
    }
    let objs = vec![main_obj.to_string_lossy().to_string(), rt_obj.to_string_lossy().to_string()];
    match req.kind {
        Kind::StaticLib => {
            let _ = fs::remove_file(&artifact);
            let ar = cc.ar.clone();
            let mut cmd = Command::new(&ar);
            cmd.arg("rcs").arg(&artifact).args(&objs);
            let o = cmd.output().map_err(|e| fail(format!("cannot run `{ar}`: {e}"), Some("install binutils (or llvm-ar) and make sure it is on PATH")))?;
            if !o.status.success() {
                return Err(fail(format!("`{ar}` failed:\n{}", String::from_utf8_lossy(&o.stderr)), None));
            }
        }
        _ => {
            let mut link = flags.clone();
            link.extend(objs.iter().cloned());
            link.push("-o".into());
            link.push(artifact.to_string_lossy().to_string());
            if req.kind == Kind::SharedLib {
                link.push("-shared".into());
            }
            if req.profile.strip && !req.profile.debug && !cc.msvc_style {
                link.push("-s".into());
            }
            if !windows {
                link.push("-lm".into());
                link.push("-pthread".into());
            }
            for l in &link_libs {
                link.push(format!("-l{l}"));
            }
            let o = Command::new(&cc.path).args(&link).output().map_err(|e| fail(format!("cannot run the C compiler `{}`: {e}", cc.path), None))?;
            if !o.status.success() {
                return Err(fail(
                    format!("linking failed:\n{}", String::from_utf8_lossy(&o.stderr).trim_end()),
                    Some("check the `[target.<os>] link` libraries in vanta.toml"),
                ));
            }
        }
    }
    if req.emit_c {
        let _ = fs::copy(&c_path, dir.join(format!("{stem}.c")));
    }
    if is_lib {
        let header = library_header(&project.name, &out.c_source);
        let _ = fs::write(dir.join(format!("{}.h", project.name)), header);
    }
    fs::write(&stamp, &key).ok();
    outcome.artifact = Some(artifact);
    Ok(outcome)
}

/// A C header declaring the library's `export` functions.
fn library_header(name: &str, c: &str) -> String {
    let guard = format!("{}_H", name.to_uppercase().replace('-', "_"));
    let mut h = format!(
        "/* C interface of the Vanta library `{name}`. Generated; do not edit. */\n#ifndef {guard}\n#define {guard}\n#include <stdint.h>\n#include <stddef.h>\n#include <stdbool.h>\n\nvoid vt_library_init(void);\n"
    );
    let mut in_decls = false;
    for line in c.lines() {
        if line.starts_with("/* ---- declarations") {
            in_decls = true;
            continue;
        }
        if line.starts_with("/* ---- globals") {
            break;
        }
        if in_decls && !line.starts_with("static") && !line.trim().is_empty() && line.ends_with(");") && !line.contains("vt_") {
            h.push_str(line);
            h.push('\n');
        }
    }
    h.push_str(&format!("\n#endif /* {guard} */\n"));
    h
}

pub struct Cc {
    pub path: String,
    pub version: String,
    pub ar: String,
    pub msvc_style: bool,
}

fn find_cc(req: &Request, manifest: Option<&Manifest>, os: &str, arch: &str) -> Result<Cc, BuildError> {
    // An invalid setting (for example VANTA_JOBS=abc) is an error, not a reason
    // to ignore the other settings such as VANTA_CC.
    let settings = pkg::config::Settings::resolve(&pkg::config::Overrides { offline: None, jobs: None, cc: req.cc.clone() }, manifest)?;
    let configured = if matches!(settings.cc.origin, pkg::config::Origin::Default) { None } else { Some(settings.cc.value.clone()) };
    let host = paths::host_os();
    let cross_windows = os == "windows" && host != "windows";
    let cross_arch = arch != paths::host_arch() && os != "none";
    let mut candidates: Vec<String> = Vec::new();
    if let Some(c) = configured {
        candidates.push(c);
    } else if cross_arch && os == "linux" {
        candidates.extend([format!("{arch}-linux-gnu-gcc")]);
    } else if cross_arch {
        return Err(fail(
            format!("no cross compiler is known for `{arch}-{os}`"),
            Some("set VANTA_CC (or `cc` in vanta.toml) to a C compiler for that target"),
        ));
    } else if cross_windows {
        candidates.extend(["x86_64-w64-mingw32-gcc".to_string(), "x86_64-w64-mingw32-clang".to_string()]);
    } else if os == "linux" && host != "linux" {
        candidates.push("x86_64-linux-gnu-gcc".into());
    } else if host == "windows" {
        // MinGW-w64 GCC first: it matches the GNU toolchain used on Linux.
        candidates.extend(["gcc".to_string(), "clang".to_string()]);
    } else {
        candidates.extend(["cc".to_string(), "gcc".to_string(), "clang".to_string()]);
    }
    for c in &candidates {
        if let Ok(o) = Command::new(c).arg("--version").output() {
            if o.status.success() {
                let version = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").to_string();
                let ar = if c.contains("mingw32-gcc") {
                    c.replace("-gcc", "-ar")
                } else if c.contains("clang") {
                    "llvm-ar".into()
                } else {
                    "ar".into()
                };
                let ar = if Command::new(&ar).arg("--version").output().is_ok() { ar } else { "ar".into() };
                // clang targeting MSVC links with link.exe: no GCC-style LTO or `-s`.
                let triple = Command::new(c).arg("-dumpmachine").output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
                let msvc_style = triple.contains("msvc");
                return Ok(Cc { path: c.clone(), version, ar, msvc_style });
            }
        }
    }
    let help = if cross_arch {
        "install a cross compiler for the target (for example `gcc-aarch64-linux-gnu`), or set VANTA_CC"
    } else if cross_windows {
        "install the MinGW-w64 cross compiler (`x86_64-w64-mingw32-gcc`), or set VANTA_CC"
    } else if host == "windows" {
        "install LLVM (clang) or MinGW-w64 GCC and add it to PATH, or set VANTA_CC"
    } else {
        "install GCC or Clang, or set VANTA_CC to a C compiler"
    };
    Err(fail(format!("no C compiler found (tried {})", candidates.join(", ")), Some(help)))
}

fn compile_flags(profile: &Profile, os: &str, freestanding: bool, shared: bool, lto_ok: bool) -> Vec<String> {
    let mut f: Vec<String> = vec!["-std=gnu11".into(), "-fno-strict-aliasing".into(), "-fopenmp-simd".into(), "-w".into()];
    f.push(format!(
        "-O{}",
        match profile.optimization {
            OptLevel::O0 => "0",
            OptLevel::O1 => "1",
            OptLevel::O2 => "2",
            OptLevel::O3 => "3",
            OptLevel::Size => "s",
            OptLevel::MinSize => "z",
        }
    ));
    if profile.debug {
        f.push("-g".into());
    }
    // LTO objects are compiler-specific bytecode: use it only when Vanta links
    // the final executable or shared library itself.
    if profile.lto && !profile.debug && lto_ok {
        f.push("-flto".into());
    }
    if freestanding {
        f.extend(["-ffreestanding".into(), "-DVT_FREESTANDING=1".into(), "-fno-builtin".into(), "-fno-stack-protector".into()]);
    } else if os != "windows" {
        f.push("-pthread".into());
    }
    if shared && os != "windows" {
        f.push("-fPIC".into());
    }
    f
}

fn run_cc(cc: &Cc, flags: &[String], inputs: &[String], extra: &[String], include: &Path, _term: &Term) -> Result<(), BuildError> {
    let mut cmd = Command::new(&cc.path);
    cmd.args(flags).arg(format!("-I{}", include.display())).args(inputs).args(extra);
    let o = cmd.output().map_err(|e| fail(format!("cannot run the C compiler `{}`: {e}", cc.path), None))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        let excerpt: String = err.lines().take(30).collect::<Vec<_>>().join("\n");
        return Err(BuildError::Message(
            format!("error[V0901]: the C compiler rejected the generated code\n{excerpt}"),
            Some("this is a bug in the Vanta compiler; please report it with the program that triggers it".into()),
        ));
    }
    Ok(())
}
