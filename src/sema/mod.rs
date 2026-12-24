//! Semantic analysis: module loading, name resolution, type checking,
//! ownership analysis and lowering to the typed IR.

pub mod check;
pub mod collect;
pub mod consteval;
pub mod layout;
pub mod load;
pub mod own;
pub mod tir;
pub mod types;

use crate::diag::{Diagnostic, Diagnostics, FileId, SourceMap};
use crate::syntax::ast;
use std::collections::HashMap;
use std::path::PathBuf;
use tir::*;
use types::*;

#[derive(Clone, Debug)]
pub struct Target {
    pub os: String,
    pub arch: String,
    pub freestanding: bool,
    pub debug: bool,
    pub contracts: bool,
    pub test: bool,
}

impl Default for Target {
    fn default() -> Self {
        Target {
            os: crate::paths::host_os().to_string(),
            arch: crate::paths::host_arch().to_string(),
            freestanding: false,
            debug: true,
            contracts: true,
            test: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symbol {
    Func(FuncId),
    Adt(AdtId),
    Iface(IfaceId),
    Global(GlobalId),
    Alias(u32),
    Module(ModuleId),
}

pub struct ModuleDef {
    pub name: String,
    pub package: String,
    pub files: Vec<FileId>,
    pub asts: Vec<ast::File>,
    /// Items declared in this module.
    pub items: HashMap<String, (Symbol, ast::Vis)>,
    /// Names brought in by `use`.
    pub imports: HashMap<String, Symbol>,
    pub doc: Option<String>,
}

pub struct AliasDef {
    pub name: String,
    pub module: ModuleId,
    pub generics: Vec<ParamId>,
    pub ty: Option<TyId>,
    pub ast: (u32, u32, Option<u32>),
    pub resolving: bool,
    pub public: bool,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct LangItems {
    pub string: Option<AdtId>,
    pub display: Option<IfaceId>,
    pub as_span: Option<IfaceId>,
    pub as_str: Option<IfaceId>,
    pub index: Option<IfaceId>,
    pub iterator: Option<IfaceId>,
    pub eq: Option<IfaceId>,
    pub ord: Option<IfaceId>,
    pub numeric: Option<IfaceId>,
    pub integer: Option<IfaceId>,
    pub float: Option<IfaceId>,
    pub copy: Option<IfaceId>,
    pub send: Option<IfaceId>,
    pub string_concat: Option<FuncId>,
    pub formatter: Option<AdtId>,
}

pub struct Program {
    pub sources: SourceMap,
    pub types: Types,
    pub modules: Vec<ModuleDef>,
    pub funcs: Vec<FuncDef>,
    pub adts: Vec<AdtDef>,
    pub ifaces: Vec<IfaceDef>,
    pub impls: Vec<ImplDef>,
    pub globals: Vec<GlobalDef>,
    pub params: Vec<GenericParamDef>,
    pub aliases: Vec<AliasDef>,
    pub lang: LangItems,
    pub entry: Option<FuncId>,
    pub entry_module: Option<ModuleId>,
    pub tests: Vec<FuncId>,
    pub target: Target,
    /// Libraries named by `extern` blocks (`link` directives), collected for the linker.
    pub link_libs: Vec<String>,
    pub prelude: Option<ModuleId>,
}

pub struct Options {
    pub roots: Vec<load::Root>,
    pub entry: PathBuf,
    pub package: String,
    pub target: Target,
    pub display_base: Option<PathBuf>,
    /// Extra files compiled into the entry module's package (test files).
    pub extra_entries: Vec<PathBuf>,
    /// Require a `main` function.
    pub require_main: bool,
}

/// Runs the whole front end. On success the program is fully checked.
pub fn analyze(options: &Options) -> (Option<Program>, Diagnostics, SourceMap) {
    let mut sources = SourceMap::default();
    let mut diags = Diagnostics::default();
    let mut loaded_modules;
    let entry_index;
    let mut extra_indices = Vec::new();
    {
        let mut loader = load::Loader::new(&options.roots, &mut sources, options.display_base.clone());
        let has_std = options.roots.iter().any(|r| r.prefix == "std");
        if has_std {
            loader.load("std.core", "std");
        }
        entry_index = loader.load_entry(&options.entry, &options.package);
        for extra in &options.extra_entries {
            if let Some(i) = loader.load_entry(extra, &options.package) {
                extra_indices.push(i);
            }
        }
        // Breadth-first over `use` declarations.
        let mut next = 0;
        while next < loader.modules.len() {
            let package = loader.modules[next].package.clone();
            let mut uses = Vec::new();
            for (_, file) in &loader.modules[next].files {
                for u in &file.uses {
                    uses.push((u.path.iter().map(|i| i.name.clone()).collect::<Vec<_>>().join("."), u.span, file_of(&loader.modules[next].files, u)));
                }
            }
            for (path, span, file) in uses {
                if loader.load(&path, &package).is_none() {
                    let mut d = Diagnostic::error("V0501", format!("module `{path}` not found"));
                    if let Some(file) = file {
                        d = d.at(file, span, "no such module");
                    }
                    if path.starts_with("std.") && !has_std {
                        d = d.help("the standard library was not found; set VANTA_ROOT to the toolchain directory");
                    } else {
                        d = d.help(format!("module `{path}` is looked up as `{}.va` or a `{}/` directory under the source root and dependencies", path.replace('.', "/"), path.replace('.', "/")));
                    }
                    diags.push(d);
                }
            }
            next += 1;
        }
        diags.extend(std::mem::take(&mut loader.diagnostics));
        loaded_modules = std::mem::take(&mut loader.modules);
    }
    if diags.has_errors() {
        return (None, diags, sources);
    }
    let Some(entry_index) = entry_index else {
        return (None, diags, sources);
    };
    let mut program = Program {
        sources: SourceMap::default(),
        types: Types::new(),
        modules: Vec::new(),
        funcs: Vec::new(),
        adts: Vec::new(),
        ifaces: Vec::new(),
        impls: Vec::new(),
        globals: Vec::new(),
        params: Vec::new(),
        aliases: Vec::new(),
        lang: LangItems::default(),
        entry: None,
        entry_module: Some(ModuleId(entry_index as u32)),
        tests: Vec::new(),
        target: options.target.clone(),
        link_libs: Vec::new(),
        prelude: None,
    };
    for m in loaded_modules.drain(..) {
        let doc = m.files.iter().find_map(|(_, f)| f.doc.clone());
        let (files, asts): (Vec<_>, Vec<_>) = m.files.into_iter().unzip();
        program.modules.push(ModuleDef {
            name: m.name,
            package: m.package,
            files,
            asts,
            items: HashMap::new(),
            imports: HashMap::new(),
            doc,
        });
    }
    if let Some(core) = program.modules.iter().position(|m| m.name == "std.core") {
        program.prelude = Some(ModuleId(core as u32));
    }
    std::mem::swap(&mut program.sources, &mut sources);
    let mut collector = collect::Collector::new(&mut program, &mut diags);
    collector.run(&options.roots);
    if !diags.has_errors() {
        check::check_program(&mut program, &mut diags);
    }
    if !diags.has_errors() {
        own::check_program(&mut program, &mut diags);
    }
    let entry_module = ModuleId(entry_index as u32);
    if !diags.has_errors() && options.require_main {
        match program.modules[entry_module.0 as usize].items.get("main") {
            Some((Symbol::Func(f), _)) => {
                let def = &program.funcs[f.0 as usize];
                let ok_ret = matches!(program.types.kind(def.ret), TyKind::Void | TyKind::Int(IntTy::I32));
                if !def.params.is_empty() || !ok_ret || !def.generics.is_empty() {
                    diags.push(
                        Diagnostic::error("V0502", "`main` must take no parameters and return `i32` or nothing")
                            .at(def.file, def.span, "invalid entry point")
                            .help("use `func main() -> i32 [ ... ]`; read arguments with `env.args()`"),
                    );
                } else {
                    program.entry = Some(*f);
                }
            }
            _ => {
                let file = program.modules[entry_module.0 as usize].files[0];
                diags.push(
                    Diagnostic::error("V0502", "no `main` function in the entry module")
                        .at(file, crate::syntax::token::Span::default(), "")
                        .help("add `func main() -> i32 [ return 0 ]`, or build a library with `--lib`"),
                );
            }
        }
    }
    // Freestanding programs may have a `main` (called from `vt_start`) without requiring one.
    if !diags.has_errors() && !options.require_main && program.entry.is_none() {
        if let Some((Symbol::Func(f), _)) = program.modules[entry_module.0 as usize].items.get("main") {
            let def = &program.funcs[f.0 as usize];
            if def.params.is_empty() && def.generics.is_empty() && matches!(program.types.kind(def.ret), TyKind::Void | TyKind::Int(IntTy::I32)) {
                program.entry = Some(*f);
            }
        }
    }
    let _ = extra_indices;
    let sources = std::mem::take(&mut program.sources);
    if diags.has_errors() {
        (None, diags, sources)
    } else {
        // Keep a copy of the sources available to later phases.
        let mut program = program;
        program.sources = sources;
        let sources_copy = clone_sources(&program.sources);
        (Some(program), diags, sources_copy)
    }
}

fn clone_sources(map: &SourceMap) -> SourceMap {
    let mut out = SourceMap::default();
    for f in &map.files {
        out.add(crate::diag::SourceFile::new(f.path.clone(), f.display.clone(), f.text.clone()));
    }
    out
}

fn file_of(files: &[(FileId, ast::File)], u: &ast::Use) -> Option<FileId> {
    files
        .iter()
        .find(|(_, f)| f.uses.iter().any(|x| std::ptr::eq(x, u)))
        .map(|(id, _)| *id)
}

impl Program {
    /// Generic parameters a function instance is keyed by, in order: those of
    /// its impl (or owning type), then its own.
    pub fn func_generics(&self, f: FuncId) -> Vec<ParamId> {
        let def = &self.funcs[f.0 as usize];
        let mut out = match (def.impl_of, def.owner) {
            (Some(i), _) => self.impls[i.0 as usize].generics.clone(),
            (None, Some(a)) => self.adts[a.0 as usize].generics.clone(),
            _ => Vec::new(),
        };
        out.extend(def.generics.iter().copied());
        out
    }

    /// The leading generic parameters bound by the receiver (impl or owner generics).
    pub fn func_prefix_generics(&self, f: FuncId) -> Vec<ParamId> {
        let def = &self.funcs[f.0 as usize];
        match (def.impl_of, def.owner) {
            (Some(i), _) => self.impls[i.0 as usize].generics.clone(),
            (None, Some(a)) => self.adts[a.0 as usize].generics.clone(),
            _ => Vec::new(),
        }
    }

    /// Generic arguments for the receiver-bound parameters of `f` when called on `recv_ty`.
    pub fn method_gargs(&self, f: FuncId, recv_ty: TyId) -> Vec<GArg> {
        let def = &self.funcs[f.0 as usize];
        let ty = self.strip_ref(recv_ty);
        match (def.impl_of, def.owner) {
            (Some(i), _) => {
                let imp = &self.impls[i.0 as usize];
                if imp.generics.is_empty() {
                    return Vec::new();
                }
                let mut s = HashMap::new();
                collect::match_type(&self.types, imp.target, ty, &imp.generics, &mut s);
                imp.generics.iter().map(|g| s.get(g).copied().unwrap_or(GArg::Ty(types::ERROR))).collect()
            }
            (None, Some(_)) => match self.types.kind(ty) {
                TyKind::Adt(_, args) => args.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    pub fn func(&self, id: FuncId) -> &FuncDef {
        &self.funcs[id.0 as usize]
    }

    pub fn adt(&self, id: AdtId) -> &AdtDef {
        &self.adts[id.0 as usize]
    }

    pub fn iface(&self, id: IfaceId) -> &IfaceDef {
        &self.ifaces[id.0 as usize]
    }

    /// Human-readable type name for diagnostics.
    pub fn ty_name(&self, id: TyId) -> String {
        match self.types.kind(id) {
            TyKind::Error => "{error}".into(),
            TyKind::Void => "void".into(),
            TyKind::Never => "never".into(),
            TyKind::Bool => "bool".into(),
            TyKind::Char => "char".into(),
            TyKind::Int(i) => i.name().into(),
            TyKind::Float(FloatTy::F32) => "f32".into(),
            TyKind::Float(FloatTy::F64) => "f64".into(),
            TyKind::IntLit => "integer literal".into(),
            TyKind::FloatLit => "float literal".into(),
            TyKind::NoneLit => "none".into(),
            TyKind::NullLit => "null".into(),
            TyKind::Str => "str".into(),
            TyKind::Array(e, Len::Known(n)) => format!("{}[{n}]", self.ty_name(*e)),
            TyKind::Array(e, Len::Param(p)) => format!("{}[{}]", self.ty_name(*e), self.params[p.0 as usize].name),
            TyKind::Span(e) => format!("span[{}]", self.ty_name(*e)),
            TyKind::Ptr(e) => format!("ptr[{}]", self.ty_name(*e)),
            TyKind::Ref(e) => format!("ref[{}]", self.ty_name(*e)),
            TyKind::Optional(e) => format!("{}?", self.ty_name(*e)),
            TyKind::Result(t, e) => format!("{} ! {}", self.ty_name(*t), self.ty_name(*e)),
            TyKind::Adt(a, args) => {
                let def = &self.adts[a.0 as usize];
                if args.is_empty() {
                    def.name.clone()
                } else {
                    let args: Vec<String> = args.iter().map(|a| self.garg_name(*a)).collect();
                    format!("{}[{}]", def.name, args.join(", "))
                }
            }
            TyKind::Param(p) => self.params[p.0 as usize].name.clone(),
            TyKind::Func(ps, r) => {
                let ps: Vec<String> = ps.iter().map(|p| self.ty_name(*p)).collect();
                if *r == VOID {
                    format!("func({})", ps.join(", "))
                } else {
                    format!("func({}) -> {}", ps.join(", "), self.ty_name(*r))
                }
            }
            TyKind::Dyn(i) => format!("dyn[{}]", self.ifaces[i.0 as usize].name),
            TyKind::Task(t) => format!("task[{}]", self.ty_name(*t)),
        }
    }

    pub fn garg_name(&self, arg: GArg) -> String {
        match arg {
            GArg::Ty(t) => self.ty_name(t),
            GArg::Const(c) => c.to_string(),
            GArg::ConstParam(p) => self.params[p.0 as usize].name.clone(),
        }
    }

    /// Whether values of this type own a resource that must be released: they
    /// move instead of copying and are dropped at the end of their scope.
    pub fn needs_drop(&self, id: TyId) -> bool {
        self.needs_drop_in(id, &Env::default(), 0)
    }

    fn needs_drop_in(&self, id: TyId, env: &Env, depth: u32) -> bool {
        if depth > 64 {
            return false;
        }
        match self.types.kind(id) {
            TyKind::Array(e, _) | TyKind::Optional(e) => self.needs_drop_in(*e, env, depth + 1),
            TyKind::Result(t, e) => self.needs_drop_in(*t, env, depth + 1) || self.needs_drop_in(*e, env, depth + 1),
            TyKind::Task(_) => true,
            TyKind::Param(p) => match env.lookup(*p) {
                Some((GArg::Ty(t), parent)) => self.needs_drop_in(t, parent, depth + 1),
                _ => !self.param_is_copy(*p),
            },
            TyKind::Adt(a, args) => {
                let def = &self.adts[a.0 as usize];
                if def.deinit.is_some() {
                    return true;
                }
                let inner = Env { map: def.generics.iter().copied().zip(args.iter().copied()).collect(), parent: Some(env) };
                def.fields
                    .iter()
                    .map(|f| f.ty)
                    .chain(def.components.iter().copied())
                    .chain(def.variants.iter().flat_map(|v| v.fields.iter().map(|(_, t)| *t)))
                    .any(|t| self.needs_drop_in(t, &inner, depth + 1))
            }
            _ => false,
        }
    }

    pub fn param_is_copy(&self, p: ParamId) -> bool {
        let def = &self.params[p.0 as usize];
        if def.const_ty.is_some() {
            return true;
        }
        let markers = [self.lang.copy, self.lang.eq, self.lang.ord, self.lang.numeric, self.lang.integer, self.lang.float];
        def.bounds.iter().any(|b| markers.contains(&Some(*b)))
    }

    /// View types borrow memory owned elsewhere. They may be passed to and
    /// returned from functions, but never stored where they could outlive it.
    pub fn is_view(&self, id: TyId) -> bool {
        self.is_view_in(id, &Env::default(), 0)
    }

    fn is_view_in(&self, id: TyId, env: &Env, depth: u32) -> bool {
        if depth > 64 {
            return false;
        }
        match self.types.kind(id) {
            TyKind::Str | TyKind::Span(_) | TyKind::Ref(_) | TyKind::Dyn(_) => true,
            TyKind::Array(e, _) | TyKind::Optional(e) => self.is_view_in(*e, env, depth + 1),
            TyKind::Result(t, e) => self.is_view_in(*t, env, depth + 1) || self.is_view_in(*e, env, depth + 1),
            TyKind::Param(p) => match env.lookup(*p) {
                Some((GArg::Ty(t), parent)) => self.is_view_in(t, parent, depth + 1),
                _ => false,
            },
            TyKind::Adt(a, args) => {
                let def = &self.adts[a.0 as usize];
                let inner = Env { map: def.generics.iter().copied().zip(args.iter().copied()).collect(), parent: Some(env) };
                def.fields
                    .iter()
                    .map(|f| f.ty)
                    .chain(def.components.iter().copied())
                    .chain(def.variants.iter().flat_map(|v| v.fields.iter().map(|(_, t)| *t)))
                    .any(|t| self.is_view_in(t, &inner, depth + 1))
            }
            _ => false,
        }
    }

    /// The type behind any number of references.
    pub fn strip_ref(&self, mut id: TyId) -> TyId {
        while let TyKind::Ref(inner) = self.types.kind(id) {
            id = *inner;
        }
        id
    }

    pub fn adt_subst(&self, ty: TyId) -> Option<(AdtId, HashMap<ParamId, GArg>)> {
        match self.types.kind(self.strip_ref(ty)) {
            TyKind::Adt(a, args) => {
                let def = &self.adts[a.0 as usize];
                Some((*a, def.generics.iter().copied().zip(args.iter().copied()).collect()))
            }
            _ => None,
        }
    }
}

/// A chain of generic substitutions used to inspect instances without interning.
#[derive(Default)]
struct Env<'a> {
    map: HashMap<ParamId, GArg>,
    parent: Option<&'a Env<'a>>,
}

impl<'a> Env<'a> {
    /// The argument for `p` and the environment it must be read in.
    fn lookup(&self, p: ParamId) -> Option<(GArg, &Env<'a>)> {
        match self.map.get(&p) {
            Some(arg) => Some((*arg, self.parent.unwrap_or(self))),
            None => self.parent.and_then(|parent| parent.lookup(p)),
        }
    }
}
