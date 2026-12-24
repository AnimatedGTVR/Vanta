//! Dependency resolution.
//!
//! [`resolve`] walks the dependency graph breadth-first from the root
//! manifest and selects exactly one version of every package:
//!
//! * **Selection.** A registry dependency gets the highest non-yanked version
//!   matching its requirement, unless `vanta.lock` pins a version that still
//!   matches (and the package is not being updated). Path and git
//!   dependencies have exactly one candidate.
//! * **Conflicts.** When a later requirement rejects the version already
//!   chosen, the resolver looks for one version that satisfies every
//!   requirement seen so far and restarts with it pinned. If none exists it
//!   reports both requirement chains. A version that violates a requirement
//!   is never chosen.
//! * **Sources.** A package name comes from one source only; the same name
//!   from two sources is an error. A locked package whose source changed is
//!   re-resolved and reported.
//! * **Scope.** The lock always covers dev-dependencies of the root and the
//!   dependencies of every `[target.<os>]`, so it is identical on every
//!   machine. The returned [`Resolution::packages`] contain only what the
//!   build needs: `target_os` dependencies, and dev-dependencies when
//!   `include_dev` is set.
//! * **Vendoring.** If `<project>/vendor/<name>-<version>/` exists for a
//!   locked registry or git package, it is used instead of the registry or
//!   network (run `vanta vendor` to create it). Its checksum is verified.
//! * **Integrity.** Every registry and git package is hashed after fetching.
//!   The hash must equal the registry's published checksum and the one in
//!   `vanta.lock`; a mismatch is a hard error naming the package and both
//!   checksums. Packages may not contain symbolic links, and path
//!   dependencies declared by a registry or git package must stay inside it.
//! * **Lockfile.** The lockfile is rewritten only when it changes. With
//!   `locked`, any change is an error instead. With `offline`, only the local
//!   caches, `srclib` and vendored packages are used.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use super::config::UserConfig;
use super::git::{self, GitCache};
use super::lock::{LOCK_FILE, LockedPackage, Lockfile};
use super::manifest::{DepSource, Dependency, GitRef, MANIFEST_FILE, Manifest};
use super::registry::{Registry, RegistryVersion, SRCLIB, VersionOrigin};
use super::semver::{Version, VersionReq};
use super::{
    PkgDiagnostic, PkgError, canonical, did_you_mean, redact_url, relative_path, sha256, slash_path,
};
use crate::term::{Term, Tone};

#[derive(Clone, Debug)]
pub struct ResolveOptions {
    /// Use only caches, `srclib` and `vendor/`.
    pub offline: bool,
    /// Fail instead of changing `vanta.lock`.
    pub locked: bool,
    /// Include the root's dev-dependencies in [`Resolution::packages`].
    pub include_dev: bool,
    /// The operating system whose `[target.<os>.dependencies]` are built.
    pub target_os: String,
    /// `Some(vec![])` updates everything; `Some(names)` only those packages.
    pub update: Option<Vec<String>>,
}

impl Default for ResolveOptions {
    fn default() -> Self {
        ResolveOptions {
            offline: false,
            locked: false,
            include_dev: false,
            target_os: crate::paths::host_os().to_string(),
            update: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ResolvedPackage {
    pub name: String,
    pub version: Version,
    /// `path+<absolute dir>`, `git+<url>[?ref]#<commit>` or `registry+<name>`.
    pub source: String,
    /// The package root: sources are in `<dir>/src`.
    pub dir: PathBuf,
    pub manifest: Manifest,
    /// `sha256:<hex>` of the package files. Empty for the root package,
    /// which is not hashed.
    pub checksum: String,
    /// Direct dependencies that are part of this build.
    pub dependencies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockChange {
    pub name: String,
    /// Version and lock source before; `None` for a new package.
    pub old: Option<(Version, String)>,
    /// Version and lock source after; `None` for a removed package.
    pub new: Option<(Version, String)>,
}

#[derive(Clone, Debug)]
pub struct Resolution {
    pub root: ResolvedPackage,
    /// Dependencies only, in topological order: dependencies before dependents.
    pub packages: Vec<ResolvedPackage>,
    /// Every locked package (all platforms, dev-dependencies included), in
    /// topological order, each listing all of its dependencies. Used by
    /// `vanta vendor` and `vanta list`.
    pub all_packages: Vec<ResolvedPackage>,
    /// The complete graph as recorded in `vanta.lock`.
    pub lockfile: Lockfile,
    /// Whether `vanta.lock` was written.
    pub lock_changed: bool,
    /// Differences from the previous lockfile.
    pub changes: Vec<LockChange>,
}

impl Resolution {
    pub fn package(&self, name: &str) -> Option<&ResolvedPackage> {
        self.packages.iter().find(|p| p.name == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SourceId {
    Path(PathBuf),
    Git { url: String, reference: GitRef },
    Registry(String),
}

impl SourceId {
    fn describe(&self) -> String {
        match self {
            SourceId::Path(p) => format!("path {}", p.display()),
            SourceId::Git { url, reference } => format!("git {} ({reference})", redact_url(url)),
            SourceId::Registry(r) => format!("registry `{r}`"),
        }
    }

    /// The lock source without the commit, e.g. `git+https://x/y?tag=v1`.
    fn git_prefix(url: &str, reference: &GitRef) -> String {
        let query = reference.query();
        if query.is_empty() {
            format!("git+{}", redact_url(url))
        } else {
            format!("git+{}?{query}", redact_url(url))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EdgeKind {
    Normal,
    Dev,
    Target,
}

#[derive(Clone, Debug)]
struct Edge {
    name: String,
    kind: EdgeKind,
    os: Option<String>,
}

#[derive(Clone, Debug)]
struct Node {
    version: Version,
    source: SourceId,
    lock_source: String,
    dir: PathBuf,
    manifest: Manifest,
    published_checksum: Option<String>,
    edges: Vec<Edge>,
    /// Path dependencies of this package must stay inside this directory.
    confine: Option<PathBuf>,
}

#[derive(Clone, Debug)]
struct Requirement {
    req: Option<VersionReq>,
    chain: Vec<String>,
}

struct Pending {
    dep: Dependency,
    /// The manifest that declares the dependency.
    declared_in: PathBuf,
    chain: Vec<String>,
    confine: Option<PathBuf>,
}

enum PassError {
    Repin(String, Version),
    Fatal(PkgError),
}

impl From<PkgError> for PassError {
    fn from(e: PkgError) -> Self {
        PassError::Fatal(e)
    }
}

struct Resolver<'a> {
    options: &'a ResolveOptions,
    term: &'a Term,
    root: &'a Manifest,
    user: UserConfig,
    git: GitCache,
    old_lock: Option<Lockfile>,
    vendor_dir: PathBuf,
    registries: HashMap<String, Registry>,
    versions: HashMap<(String, String), Vec<RegistryVersion>>,
}

/// Resolves, fetches and verifies the dependencies of `manifest`, writing
/// `vanta.lock` when it changes (see the module documentation).
pub fn resolve(
    manifest: &Manifest,
    options: &ResolveOptions,
    term: &Term,
) -> Result<Resolution, PkgError> {
    term.status(Tone::Accent, "Resolving", "dependencies");
    let user = UserConfig::load()?;
    let cache_dir = user
        .cache_dir
        .clone()
        .unwrap_or_else(|| crate::paths::vanta_home().join("cache"));
    let lock_path = manifest.dir.join(LOCK_FILE);
    let old_lock = Lockfile::load(&lock_path)?;
    if options.locked && old_lock.is_none() {
        return Err(
            PkgError::msg("`--locked` was given but there is no vanta.lock")
                .with_help("run `vanta install` (without --locked) to create it"),
        );
    }
    if let Some(names) = &options.update {
        for name in names {
            let known = old_lock.as_ref().is_some_and(|l| l.find(name).is_some())
                || manifest
                    .dependencies
                    .iter()
                    .chain(&manifest.dev_dependencies)
                    .chain(manifest.targets.values().flat_map(|t| &t.dependencies))
                    .any(|d| &d.name == name);
            if !known {
                return Err(PkgError::usage(format!(
                    "`{name}` is not a dependency of this project"
                )));
            }
        }
    }
    let mut resolver = Resolver {
        options,
        term,
        root: manifest,
        user,
        git: GitCache::new(&cache_dir, options.offline),
        old_lock,
        vendor_dir: manifest.dir.join("vendor"),
        registries: HashMap::new(),
        versions: HashMap::new(),
    };
    let mut pins: HashMap<String, Version> = HashMap::new();
    let mut nodes = None;
    for _ in 0..64 {
        match resolver.pass(&pins) {
            Ok(n) => {
                nodes = Some(n);
                break;
            }
            Err(PassError::Repin(name, version)) => {
                pins.insert(name, version);
            }
            Err(PassError::Fatal(e)) => return Err(e),
        }
    }
    let Some(nodes) = nodes else {
        return Err(PkgError::msg(
            "dependency resolution did not settle after 64 attempts",
        ));
    };
    for registry in resolver.registries.values() {
        for w in &registry.warnings {
            term.warning(w);
        }
    }
    let root_edges = resolver.root_edges();
    let order = topological_order(&manifest.package.name, &root_edges, &nodes)?;
    let checksums = resolver.verify(&nodes)?;

    let lockfile = Lockfile {
        packages: nodes
            .iter()
            .map(|(name, node)| LockedPackage {
                name: name.clone(),
                version: node.version.clone(),
                source: node.lock_source.clone(),
                checksum: (!matches!(node.source, SourceId::Path(_)))
                    .then(|| checksums[name].clone()),
                dependencies: node.edges.iter().map(|e| e.name.clone()).collect(),
            })
            .collect(),
    };
    let changes = diff(resolver.old_lock.as_ref(), &lockfile);
    let lock_path = manifest.dir.join(LOCK_FILE);
    let lock_changed = if options.locked {
        if lockfile.differs_from_disk(&lock_path) {
            let detail = changes
                .first()
                .map(describe_change)
                .unwrap_or_else(|| "its formatting is out of date".into());
            return Err(PkgError::msg(format!(
                "vanta.lock needs to be updated ({detail}), but `--locked` was given"
            ))
            .with_help("run `vanta install` without --locked and commit the new vanta.lock"));
        }
        false
    } else {
        for change in &changes {
            let (verb, tone) = match (&change.old, &change.new) {
                (None, Some(_)) => ("Installing", Tone::Good),
                (Some(_), None) => ("Removing", Tone::Warn),
                _ => ("Updating", Tone::Accent),
            };
            term.status(tone, verb, &describe_change(change));
        }
        let written = lockfile.write_if_changed(&lock_path)?;
        if written {
            term.status(Tone::Accent, "Locking", "dependency graph");
        }
        written
    };

    // What this build needs.
    let target_os = options.target_os.as_str();
    let wanted = |e: &Edge, root: bool| match e.kind {
        EdgeKind::Normal => true,
        EdgeKind::Dev => root && options.include_dev,
        EdgeKind::Target => e.os.as_deref() == Some(target_os),
    };
    let mut reachable: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = root_edges
        .iter()
        .filter(|e| wanted(e, true))
        .map(|e| e.name.clone())
        .collect();
    while let Some(name) = stack.pop() {
        if reachable.insert(name.clone()) {
            stack.extend(
                nodes[&name]
                    .edges
                    .iter()
                    .filter(|e| wanted(e, false))
                    .map(|e| e.name.clone()),
            );
        }
    }
    let make = |name: &String, all: bool| {
        let node = &nodes[name];
        ResolvedPackage {
            name: name.clone(),
            version: node.version.clone(),
            source: match &node.source {
                SourceId::Path(p) => format!("path+{}", p.display()),
                _ => node.lock_source.clone(),
            },
            dir: node.dir.clone(),
            manifest: node.manifest.clone(),
            checksum: checksums[name].clone(),
            dependencies: node
                .edges
                .iter()
                .filter(|e| all || wanted(e, false))
                .map(|e| e.name.clone())
                .collect(),
        }
    };
    let packages = order
        .iter()
        .filter(|n| reachable.contains(*n))
        .map(|n| make(n, false))
        .collect();
    let all_packages = order.iter().map(|n| make(n, true)).collect();
    let root = ResolvedPackage {
        name: manifest.package.name.clone(),
        version: manifest.package.version.clone(),
        source: format!("path+{}", manifest.dir.display()),
        dir: manifest.dir.clone(),
        manifest: manifest.clone(),
        checksum: String::new(),
        dependencies: root_edges
            .iter()
            .filter(|e| wanted(e, true))
            .map(|e| e.name.clone())
            .collect(),
    };
    Ok(Resolution {
        root,
        packages,
        all_packages,
        lockfile,
        lock_changed,
        changes,
    })
}

fn describe_change(c: &LockChange) -> String {
    match (&c.old, &c.new) {
        (None, Some((v, s))) => format!("{} v{v} ({})", c.name, short_source(s)),
        (Some((v, _)), None) => format!("{} v{v}", c.name),
        (Some((ov, os)), Some((nv, ns))) if ov == nv => {
            format!(
                "{} v{nv} ({} -> {})",
                c.name,
                short_source(os),
                short_source(ns)
            )
        }
        (Some((ov, _)), Some((nv, _))) => format!("{} v{ov} -> v{nv}", c.name),
        (None, None) => c.name.clone(),
    }
}

/// `registry+srclib` → `srclib`; git sources lose the commit.
pub fn short_source(source: &str) -> String {
    if let Some(r) = source.strip_prefix("registry+") {
        r.to_string()
    } else if let Some(p) = source.strip_prefix("path+") {
        p.to_string()
    } else if let Some(g) = source.strip_prefix("git+") {
        match g.rsplit_once('#') {
            Some((url, commit)) => format!("{url}#{}", &commit[..commit.len().min(8)]),
            None => g.to_string(),
        }
    } else {
        source.to_string()
    }
}

fn diff(old: Option<&Lockfile>, new: &Lockfile) -> Vec<LockChange> {
    let mut changes = Vec::new();
    let empty = Lockfile::default();
    let old = old.unwrap_or(&empty);
    for p in &new.packages {
        match old.find(&p.name) {
            Some(o) if o.version == p.version && o.source == p.source => {}
            o => changes.push(LockChange {
                name: p.name.clone(),
                old: o.map(|o| (o.version.clone(), o.source.clone())),
                new: Some((p.version.clone(), p.source.clone())),
            }),
        }
    }
    for o in &old.packages {
        if new.find(&o.name).is_none() {
            changes.push(LockChange {
                name: o.name.clone(),
                old: Some((o.version.clone(), o.source.clone())),
                new: None,
            });
        }
    }
    changes.sort_by(|a, b| a.name.cmp(&b.name));
    changes
}

fn chain_text(chain: &[String], name: &str) -> String {
    let mut parts: Vec<&str> = chain.iter().map(String::as_str).collect();
    parts.push(name);
    parts.join(" -> ")
}

fn topological_order(
    root: &str,
    root_edges: &[Edge],
    nodes: &BTreeMap<String, Node>,
) -> Result<Vec<String>, PkgError> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Visiting,
        Done,
    }
    fn visit(
        name: &str,
        nodes: &BTreeMap<String, Node>,
        marks: &mut HashMap<String, Mark>,
        path: &mut Vec<String>,
        out: &mut Vec<String>,
    ) -> Result<(), PkgError> {
        match marks.get(name) {
            Some(Mark::Done) => return Ok(()),
            Some(Mark::Visiting) => {
                let start = path.iter().position(|p| p == name).unwrap_or(0);
                let mut cycle: Vec<&str> = path[start..].iter().map(String::as_str).collect();
                cycle.push(name);
                return Err(PkgError::msg(format!("dependency cycle: {}", cycle.join(" -> ")))
                    .with_help("packages cannot depend on each other in a loop; move the shared code into a separate package"));
            }
            None => {}
        }
        marks.insert(name.to_string(), Mark::Visiting);
        path.push(name.to_string());
        let mut deps: Vec<&str> = nodes[name].edges.iter().map(|e| e.name.as_str()).collect();
        deps.sort();
        deps.dedup();
        for d in deps {
            visit(d, nodes, marks, path, out)?;
        }
        path.pop();
        marks.insert(name.to_string(), Mark::Done);
        out.push(name.to_string());
        Ok(())
    }
    let mut marks = HashMap::new();
    let mut out = Vec::new();
    let mut path = vec![root.to_string()];
    let mut start: Vec<&str> = root_edges.iter().map(|e| e.name.as_str()).collect();
    start.sort();
    start.dedup();
    for name in start {
        visit(name, nodes, &mut marks, &mut path, &mut out)?;
    }
    for name in nodes.keys() {
        visit(name, nodes, &mut marks, &mut path, &mut out)?;
    }
    Ok(out)
}

fn edges_of(manifest: &Manifest, root: bool) -> Vec<(Dependency, EdgeKind, Option<String>)> {
    let mut out: Vec<(Dependency, EdgeKind, Option<String>)> = manifest
        .dependencies
        .iter()
        .map(|d| (d.clone(), EdgeKind::Normal, None))
        .collect();
    if root {
        out.extend(
            manifest
                .dev_dependencies
                .iter()
                .map(|d| (d.clone(), EdgeKind::Dev, None)),
        );
    }
    for (os, target) in &manifest.targets {
        out.extend(
            target
                .dependencies
                .iter()
                .map(|d| (d.clone(), EdgeKind::Target, Some(os.clone()))),
        );
    }
    out
}

impl Resolver<'_> {
    fn root_edges(&self) -> Vec<Edge> {
        edges_of(self.root, true)
            .into_iter()
            .map(|(d, kind, os)| Edge {
                name: d.name,
                kind,
                os,
            })
            .collect()
    }

    fn updating(&self, name: &str) -> bool {
        match &self.options.update {
            Some(names) => names.is_empty() || names.iter().any(|n| n == name),
            None => false,
        }
    }

    fn locked(&self, name: &str) -> Option<&LockedPackage> {
        if self.updating(name) {
            return None;
        }
        self.old_lock.as_ref()?.find(name)
    }

    fn vendored(&self, name: &str, version: &Version) -> Option<PathBuf> {
        let dir = self.vendor_dir.join(format!("{name}-{version}"));
        dir.join(MANIFEST_FILE).is_file().then_some(dir)
    }

    fn pass(
        &mut self,
        pins: &HashMap<String, Version>,
    ) -> Result<BTreeMap<String, Node>, PassError> {
        let root = self.root;
        let mut nodes: BTreeMap<String, Node> = BTreeMap::new();
        let mut requirements: HashMap<String, Vec<Requirement>> = HashMap::new();
        let mut queue: VecDeque<Pending> = edges_of(root, true)
            .into_iter()
            .map(|(dep, _, _)| Pending {
                dep,
                declared_in: root.path.clone(),
                chain: vec![root.package.name.clone()],
                confine: None,
            })
            .collect();
        while let Some(item) = queue.pop_front() {
            let dep = &item.dep;
            let name = dep.name.as_str();
            if name == root.package.name {
                return Err(PkgError::msg(format!(
                    "dependency cycle: {}",
                    chain_text(&item.chain, name)
                ))
                .into());
            }
            let source = self.source_id(&item)?;
            let requirement = Requirement {
                req: dep.req.clone(),
                chain: item.chain.clone(),
            };
            if let Some(node) = nodes.get(name) {
                if node.source != source {
                    let first = &requirements[name][0];
                    return Err(PkgError::msg(format!(
                        "package `{name}` is required from two different sources:\n  {} from {}\n  {} from {}",
                        chain_text(&first.chain, name),
                        node.source.describe(),
                        chain_text(&item.chain, name),
                        source.describe(),
                    ))
                    .with_help("every package must come from one source; make the declarations agree")
                    .into());
                }
                if let Some(req) = &dep.req
                    && !req.matches(&node.version)
                {
                    if let SourceId::Registry(registry) = &source {
                        let all: Vec<&VersionReq> = requirements[name]
                            .iter()
                            .filter_map(|r| r.req.as_ref())
                            .chain(std::iter::once(req))
                            .collect();
                        let versions = self.registry_versions(registry, name)?;
                        if let Some(best) = versions
                            .iter()
                            .rev()
                            .find(|v| !v.yanked && all.iter().all(|r| r.matches(&v.version)))
                            && pins.get(name) != Some(&best.version)
                        {
                            return Err(PassError::Repin(name.to_string(), best.version.clone()));
                        }
                    }
                    return Err(self
                        .conflict(
                            name,
                            &node.version,
                            &requirements[name],
                            &requirement,
                            &source,
                        )
                        .into());
                }
                requirements
                    .get_mut(name)
                    .expect("recorded")
                    .push(requirement);
                continue;
            }
            let node = self.select(&item, &source, pins.get(name))?;
            let confine = match node.source {
                SourceId::Path(_) => item.confine.clone(),
                _ => Some(node.dir.clone()),
            };
            for (d, _, _) in edges_of(&node.manifest, false) {
                queue.push_back(Pending {
                    dep: d,
                    declared_in: node.manifest.path.clone(),
                    chain: {
                        let mut c = item.chain.clone();
                        c.push(name.to_string());
                        c
                    },
                    confine: confine.clone(),
                });
            }
            requirements.insert(name.to_string(), vec![requirement]);
            let mut node = node;
            node.confine = confine;
            nodes.insert(name.to_string(), node);
        }
        Ok(nodes)
    }

    fn conflict(
        &mut self,
        name: &str,
        selected: &Version,
        earlier: &[Requirement],
        new: &Requirement,
        source: &SourceId,
    ) -> PkgError {
        let first = earlier
            .iter()
            .find(|r| r.req.as_ref().is_some_and(|q| q.matches(selected)))
            .unwrap_or(&earlier[0]);
        let show = |r: &Requirement| {
            format!(
                "  {} requires `{name} {}`",
                r.chain.join(" -> "),
                r.req.as_ref().map_or("*".to_string(), |q| q.to_string())
            )
        };
        let mut message = format!(
            "conflicting requirements for package `{name}`:\n{}\n{}",
            show(first),
            show(new)
        );
        let help = match source {
            SourceId::Registry(registry) => {
                let available: Vec<String> = self
                    .registry_versions(registry, name)
                    .map(|vs| {
                        vs.iter()
                            .filter(|v| !v.yanked)
                            .map(|v| v.version.to_string())
                            .collect()
                    })
                    .unwrap_or_default();
                format!(
                    "no version of `{name}` satisfies both (available in {registry}: {})",
                    if available.is_empty() {
                        "none".to_string()
                    } else {
                        available.join(", ")
                    }
                )
            }
            _ => {
                message.push_str(&format!(
                    "\n  but {} provides v{selected}",
                    source.describe()
                ));
                "change the requirement or the dependency's version so they agree".to_string()
            }
        };
        PkgError::msg(message).with_help(help)
    }

    fn source_id(&self, item: &Pending) -> Result<SourceId, PkgError> {
        let dep = &item.dep;
        let base = item.declared_in.parent().unwrap_or(Path::new("."));
        let missing = |message: String, help: &str| {
            PkgError::Diagnostics(vec![
                PkgDiagnostic::new(&item.declared_in, dep.pos, message).with_help(help),
            ])
        };
        Ok(match &dep.source {
            DepSource::Path(p) => {
                let dir = base.join(p);
                let dir = canonical(&dir).map_err(|_| {
                    missing(
                        format!(
                            "path dependency `{}` not found at `{}`",
                            dep.name,
                            p.display()
                        ),
                        "the path is relative to the vanta.toml that declares it",
                    )
                })?;
                if !dir.join(MANIFEST_FILE).is_file() {
                    return Err(missing(
                        format!(
                            "`{}` has no vanta.toml (path dependency `{}`)",
                            p.display(),
                            dep.name
                        ),
                        "a path dependency must point at a Vanta project directory",
                    ));
                }
                if let Some(confine) = &item.confine
                    && !dir.starts_with(confine)
                {
                    return Err(missing(
                        format!(
                            "path dependency `{}` leads outside its package (`{}`)",
                            dep.name,
                            p.display()
                        ),
                        "registry and git packages may only use path dependencies inside themselves",
                    ));
                }
                SourceId::Path(dir)
            }
            DepSource::Git { url, reference } => {
                let url = if git::is_remote(url) || url.starts_with("file://") {
                    url.clone()
                } else {
                    let dir = canonical(&base.join(url)).map_err(|_| {
                        missing(
                            format!("git repository `{url}` for `{}` not found", dep.name),
                            "local git paths are relative to the vanta.toml that declares them",
                        )
                    })?;
                    dir.to_string_lossy().into_owned()
                };
                SourceId::Git {
                    url,
                    reference: reference.clone(),
                }
            }
            DepSource::Registry(r) => SourceId::Registry(r.clone()),
        })
    }

    fn registry(&mut self, name: &str) -> Result<&mut Registry, PkgError> {
        if !self.registries.contains_key(name) {
            let registry = if name == SRCLIB {
                Registry::srclib()
            } else {
                let Some(config) = self.user.registries.get(name) else {
                    let known: Vec<&str> =
                        self.user.registries.keys().map(String::as_str).collect();
                    let mut err = PkgError::msg(format!("unknown registry `{name}`"));
                    err = match did_you_mean(name, &known) {
                        Some(s) => err.with_help(format!("did you mean `{s}`?")),
                        None => err.with_help(format!(
                            "configure it in {} under [registries.{name}] with `index = \"...\"`",
                            self.user.path.display()
                        )),
                    };
                    return Err(err);
                };
                Registry::open(config, &mut self.git, self.term)?
            };
            self.registries.insert(name.to_string(), registry);
        }
        Ok(self.registries.get_mut(name).expect("inserted"))
    }

    fn registry_versions(
        &mut self,
        registry: &str,
        name: &str,
    ) -> Result<Vec<RegistryVersion>, PkgError> {
        let key = (registry.to_string(), name.to_string());
        if let Some(v) = self.versions.get(&key) {
            return Ok(v.clone());
        }
        let versions = self.registry(registry)?.versions(name)?;
        self.versions.insert(key, versions.clone());
        Ok(versions)
    }

    fn load_dependency(
        &self,
        dir: &Path,
        expected: &str,
        what: &str,
    ) -> Result<Manifest, PkgError> {
        let manifest = Manifest::load(&dir.join(MANIFEST_FILE))?;
        if manifest.package.name != expected {
            return Err(PkgError::msg(format!(
                "dependency `{expected}` points to package `{}` ({what})",
                manifest.package.name
            ))
            .with_help(format!(
                "the dependency key must match the package name; rename it to `{}`",
                manifest.package.name
            )));
        }
        Ok(manifest)
    }

    fn check_req(&self, item: &Pending, manifest: &Manifest, what: &str) -> Result<(), PkgError> {
        if let Some(req) = &item.dep.req
            && !req.matches(&manifest.package.version)
        {
            return Err(PkgError::msg(format!(
                "`{}` requires `{} {req}`, but {what} provides v{}",
                item.chain.join(" -> "),
                item.dep.name,
                manifest.package.version
            )));
        }
        Ok(())
    }

    fn node(
        &self,
        manifest: Manifest,
        source: &SourceId,
        lock_source: String,
        published: Option<String>,
    ) -> Node {
        let edges = edges_of(&manifest, false)
            .into_iter()
            .map(|(d, kind, os)| Edge {
                name: d.name,
                kind,
                os,
            })
            .collect();
        Node {
            version: manifest.package.version.clone(),
            source: source.clone(),
            lock_source,
            dir: manifest.dir.clone(),
            manifest,
            published_checksum: published,
            edges,
            confine: None,
        }
    }

    fn select(
        &mut self,
        item: &Pending,
        source: &SourceId,
        pin: Option<&Version>,
    ) -> Result<Node, PassError> {
        let name = item.dep.name.as_str();
        match source {
            SourceId::Path(dir) => {
                let manifest = self.load_dependency(dir, name, &format!("at {}", dir.display()))?;
                self.check_req(
                    item,
                    &manifest,
                    &format!("the package at {}", dir.display()),
                )?;
                let rel = relative_path(&self.root.dir, dir);
                Ok(self.node(manifest, source, format!("path+{}", slash_path(&rel)), None))
            }
            SourceId::Git { url, reference } => {
                let prefix = SourceId::git_prefix(url, reference);
                let locked = self.locked(name).and_then(|l| {
                    let commit = l.source.strip_prefix(&prefix)?.strip_prefix('#')?;
                    Some((commit.to_string(), l.version.clone()))
                });
                let label = format!("{name} ({})", redact_url(url));
                let (commit, dir) = match &locked {
                    Some((commit, version)) if self.vendored(name, version).is_some() => (
                        commit.clone(),
                        self.vendored(name, version).expect("checked"),
                    ),
                    Some((commit, _)) if self.git.checkout_path(name, commit).is_dir() => {
                        (commit.clone(), self.git.checkout_path(name, commit))
                    }
                    _ => {
                        let locked_commit = locked.as_ref().map(|(c, _)| c.as_str());
                        let commit =
                            self.git
                                .resolve(url, reference, locked_commit, &label, self.term)?;
                        let dir = self.git.checkout(url, &commit, name)?;
                        (commit, dir)
                    }
                };
                let manifest = self.load_dependency(&dir, name, &label)?;
                self.check_req(item, &manifest, &label)?;
                Ok(self.node(manifest, source, format!("{prefix}#{commit}"), None))
            }
            SourceId::Registry(registry) => self.select_registry(item, registry, source, pin),
        }
    }

    fn select_registry(
        &mut self,
        item: &Pending,
        registry: &str,
        source: &SourceId,
        pin: Option<&Version>,
    ) -> Result<Node, PassError> {
        let name = item.dep.name.as_str();
        let req = item.dep.req.clone().unwrap_or(VersionReq::STAR);
        let lock_source = format!("registry+{registry}");
        let locked = self
            .locked(name)
            .filter(|l| l.source == lock_source && req.matches(&l.version))
            .map(|l| l.version.clone());
        // A vendored copy of the locked version needs no registry access at all.
        if pin.is_none()
            && let Some(version) = &locked
            && let Some(dir) = self.vendored(name, version)
        {
            let manifest = self.load_dependency(&dir, name, "vendored copy")?;
            if &manifest.package.version != version {
                return Err(PkgError::msg(format!(
                    "vendor/{name}-{version} contains version {} of `{name}`",
                    manifest.package.version
                ))
                .into());
            }
            return Ok(self.node(manifest, source, lock_source, None));
        }
        let versions = self.registry_versions(registry, name)?;
        if versions.is_empty() {
            let mut err = PkgError::msg(format!(
                "package `{name}` was not found in registry `{registry}`"
            ));
            err = if registry == SRCLIB {
                err.with_help(format!(
                    "srclib is the source library bundled with the toolchain ({}); use `vanta search` to see what it contains, or add a `path` or `git` source",
                    crate::paths::srclib_dir().display()
                ))
            } else {
                err.with_help("use `vanta search` to list the packages of configured registries")
            };
            return Err(err.into());
        }
        let chosen = if let Some(pin) = pin.filter(|p| req.matches(p)) {
            versions.iter().find(|v| &v.version == pin)
        } else if let Some(version) = &locked
            && let Some(v) = versions.iter().find(|v| &v.version == version)
        {
            Some(v)
        } else {
            versions
                .iter()
                .rev()
                .find(|v| !v.yanked && req.matches(&v.version))
        };
        let Some(chosen) = chosen.cloned() else {
            let available: Vec<String> = versions
                .iter()
                .map(|v| format!("{}{}", v.version, if v.yanked { " (yanked)" } else { "" }))
                .collect();
            return Err(PkgError::msg(format!(
                "no version of `{name}` in registry `{registry}` matches `{req}` (required by {})",
                item.chain.join(" -> ")
            ))
            .with_help(format!("available versions: {}", available.join(", ")))
            .into());
        };
        let version = chosen.version.clone();
        let dir = if let Some(dir) = self.vendored(name, &version) {
            dir
        } else {
            match &chosen.origin {
                VersionOrigin::Dir(dir) => dir.clone(),
                VersionOrigin::Git { url, rev } => {
                    let checkout = self.git.checkout_path(name, rev);
                    if checkout.is_dir() {
                        checkout
                    } else {
                        let label = format!("{name} v{version}");
                        let commit = self.git.resolve(
                            url,
                            &GitRef::Rev(rev.clone()),
                            Some(rev),
                            &label,
                            self.term,
                        )?;
                        if &commit != rev {
                            return Err(PkgError::msg(format!(
                                "registry `{registry}` lists {label} at commit {rev}, but git resolved {commit}"
                            ))
                            .into());
                        }
                        self.git.checkout(url, rev, name)?
                    }
                }
            }
        };
        let manifest = self.load_dependency(&dir, name, &format!("registry `{registry}`"))?;
        if manifest.package.version != version {
            return Err(PkgError::msg(format!(
                "registry `{registry}` lists `{name} v{version}`, but the package's vanta.toml says v{}",
                manifest.package.version
            ))
            .into());
        }
        self.term
            .verbose_status("Selected", &format!("{name} v{version} ({registry})"));
        Ok(self.node(manifest, source, lock_source, chosen.checksum.clone()))
    }

    /// Hashes every package and checks the hashes against the registry and
    /// the previous lockfile.
    fn verify(&self, nodes: &BTreeMap<String, Node>) -> Result<HashMap<String, String>, PkgError> {
        if nodes
            .values()
            .any(|n| !matches!(n.source, SourceId::Path(_)))
        {
            self.term.status(Tone::Accent, "Verifying", "checksums");
        }
        let mut sums = HashMap::new();
        for (name, node) in nodes {
            let actual = sha256::package_checksum(&node.dir).map_err(|e| {
                PkgError::msg(format!(
                    "cannot hash package `{name}` at {}: {e}",
                    node.dir.display()
                ))
            })?;
            if let Some(published) = &node.published_checksum
                && published != &actual
            {
                return Err(PkgError::msg(format!(
                    "checksum mismatch for `{name} v{}` from {}:\n  registry publishes {published}\n  files hash to      {actual}",
                    node.version,
                    node.source.describe()
                ))
                .with_help("the package's files do not match what the registry published; do not use it until the registry is fixed"));
            }
            if !matches!(node.source, SourceId::Path(_))
                && let Some(locked) = self.old_lock.as_ref().and_then(|l| l.find(name))
                && locked.version == node.version
                && locked.source == node.lock_source
                && let Some(expected) = &locked.checksum
                && expected != &actual
            {
                if self.updating(name) {
                    self.term.warning(&format!(
                        "the contents of `{name} v{}` changed since it was locked; accepting the new checksum because it is being updated",
                        node.version
                    ));
                } else {
                    return Err(PkgError::msg(format!(
                        "checksum mismatch for `{name} v{}` ({}):\n  vanta.lock expects {expected}\n  files hash to      {actual}",
                        node.version,
                        short_source(&node.lock_source)
                    ))
                    .with_help(format!(
                        "the package changed after it was locked, which can mean tampering; if you trust the change, run `vanta update {name}`"
                    )));
                }
            }
            sums.insert(name.clone(), actual);
        }
        Ok(sums)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_sources() {
        assert_eq!(short_source("registry+srclib"), "srclib");
        assert_eq!(short_source("path+../x"), "../x");
        assert_eq!(
            short_source("git+https://h/x?tag=v1#0123456789abcdef"),
            "https://h/x?tag=v1#01234567"
        );
    }

    #[test]
    fn lock_diff() {
        let p = |name: &str, v: &str| LockedPackage {
            name: name.into(),
            version: Version::parse(v).unwrap(),
            source: "registry+srclib".into(),
            checksum: None,
            dependencies: vec![],
        };
        let old = Lockfile {
            packages: vec![p("a", "1.0.0"), p("b", "1.0.0")],
        };
        let new = Lockfile {
            packages: vec![p("a", "1.1.0"), p("c", "0.1.0")],
        };
        let changes = diff(Some(&old), &new);
        let text: Vec<String> = changes.iter().map(describe_change).collect();
        assert_eq!(
            text,
            ["a v1.0.0 -> v1.1.0", "b v1.0.0", "c v0.1.0 (srclib)"]
        );
    }
}
