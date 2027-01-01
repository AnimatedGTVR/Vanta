//! Declaration collection: registers every item, resolves imports, type
//! expressions, aliases and signatures. Bodies are checked later in `check`.

use super::tir::*;
use super::types::*;
use super::*;
use crate::diag::{DiagExt, Diagnostic, Diagnostics, FileId, suggest};
use crate::syntax::ast::{self, GenericKind, ItemKind, MemberKind, ParamMode, TypeArg, TypeExprKind, Vis};
use crate::syntax::token::Span;
use std::collections::{HashMap, HashSet};

pub const BUILTIN_TYPES: &[&str] = &[
    "i8", "i16", "i32", "i64", "isize", "u8", "u16", "u32", "u64", "usize", "f32", "f64", "bool", "char", "str", "void", "span", "ptr", "ref", "dyn", "task",
    "never", "int", "float", "string",
];

/// Names in scope while resolving a type expression.
#[derive(Clone, Default)]
pub struct TypeScope {
    pub module: Option<ModuleId>,
    pub generics: HashMap<String, ParamId>,
    pub self_ty: Option<TyId>,
    pub file: FileId,
}

pub struct Collector<'p> {
    pub p: &'p mut Program,
    pub diags: &'p mut Diagnostics,
    /// Bounds and requirements to verify once all impls are known.
    pub pending_bounds: Vec<(TyId, FileId, Span)>,
}

impl<'p> Collector<'p> {
    pub fn new(p: &'p mut Program, diags: &'p mut Diagnostics) -> Collector<'p> {
        Collector { p, diags, pending_bounds: Vec::new() }
    }

    pub fn error(&mut self, code: &'static str, file: FileId, span: Span, message: impl Into<String>, label: impl Into<String>) -> &mut Diagnostic {
        self.diags.push(Diagnostic::error(code, message).at(file, span, label));
        self.diags.list.last_mut().unwrap()
    }

    pub fn run(&mut self, _roots: &[load::Root]) {
        let module_count = self.p.modules.len();
        for m in 0..module_count {
            self.expand_compile(ModuleId(m as u32));
        }
        for m in 0..module_count {
            self.declare_module(ModuleId(m as u32));
        }
        for m in 0..module_count {
            self.resolve_imports(ModuleId(m as u32));
        }
        self.find_lang_items();
        for m in 0..module_count {
            self.signatures(ModuleId(m as u32));
        }
        // Aliases that were never referenced still need checking.
        for a in 0..self.p.aliases.len() {
            self.alias_type(a as u32);
        }
        let pending = std::mem::take(&mut self.pending_bounds);
        for (ty, file, span) in pending {
            self.check_type_bounds(ty, file, span);
        }
        self.check_impls();
    }

    // ----- compile-time conditional items --------------------------------

    fn expand_compile(&mut self, m: ModuleId) {
        let mut asts = std::mem::take(&mut self.p.modules[m.0 as usize].asts);
        let files = self.p.modules[m.0 as usize].files.clone();
        for (fi, file) in asts.iter_mut().enumerate() {
            let items = std::mem::take(&mut file.items);
            file.items = self.expand_items(items, files[fi]);
        }
        self.p.modules[m.0 as usize].asts = asts;
    }

    fn expand_items(&mut self, items: Vec<ast::Item>, file: FileId) -> Vec<ast::Item> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            match item.kind {
                ItemKind::Compile(inner) => out.extend(self.expand_items(inner, file)),
                ItemKind::CompileWhen { cond, then, otherwise } => {
                    let chosen = match self.eval_target_cond(&cond, file) {
                        Some(true) => then,
                        Some(false) => otherwise,
                        None => Vec::new(),
                    };
                    out.extend(self.expand_items(chosen, file));
                }
                kind => out.push(ast::Item { kind, ..item }),
            }
        }
        out
    }

    /// Evaluates a `compile when` condition: `target.os == "linux"`, `build.debug`, `&&`, `||`, `!`.
    pub fn eval_target_cond(&mut self, e: &ast::Expr, file: FileId) -> Option<bool> {
        use ast::ExprKind as E;
        match &e.kind {
            E::Bool(b) => Some(*b),
            E::Unary(ast::UnOp::Not, inner) => self.eval_target_cond(inner, file).map(|b| !b),
            E::Binary(ast::BinOp::And, a, b) => Some(self.eval_target_cond(a, file)? && self.eval_target_cond(b, file)?),
            E::Binary(ast::BinOp::Or, a, b) => Some(self.eval_target_cond(a, file)? || self.eval_target_cond(b, file)?),
            E::Binary(op @ (ast::BinOp::Eq | ast::BinOp::Ne), a, b) => {
                let left = self.target_value(a, file)?;
                let right = match &b.kind {
                    E::Str(s) => s.clone(),
                    _ => self.target_value(b, file)?,
                };
                Some((left == right) == (*op == ast::BinOp::Eq))
            }
            E::Field(..) => {
                let v = self.target_value(e, file)?;
                match v.as_str() {
                    "true" => Some(true),
                    "false" => Some(false),
                    _ => {
                        self.error("V0401", file, e.span, "compile-time condition is not a boolean", "compare it with a string: `target.os == \"linux\"`");
                        None
                    }
                }
            }
            _ => {
                self.error(
                    "V0401",
                    file,
                    e.span,
                    "unsupported compile-time condition",
                    "use `target.os`, `target.arch`, `build.debug`, `build.freestanding` or `build.test` with `==`, `&&`, `||`, `!`",
                );
                None
            }
        }
    }

    fn target_value(&mut self, e: &ast::Expr, file: FileId) -> Option<String> {
        use ast::ExprKind as E;
        if let E::Field(base, name) = &e.kind {
            if let E::Ident(root) = &base.kind {
                let t = &self.p.target;
                let v = match (root.as_str(), name.name.as_str()) {
                    ("target", "os") => Some(t.os.clone()),
                    ("target", "arch") => Some(t.arch.clone()),
                    ("build", "debug") => Some(t.debug.to_string()),
                    ("build", "release") => Some((!t.debug).to_string()),
                    ("build", "freestanding") => Some(t.freestanding.to_string()),
                    ("build", "hosted") => Some((!t.freestanding).to_string()),
                    ("build", "test") => Some(t.test.to_string()),
                    ("build", "contracts") => Some(t.contracts.to_string()),
                    _ => None,
                };
                if v.is_some() {
                    return v;
                }
            }
        }
        if let E::Str(s) = &e.kind {
            return Some(s.clone());
        }
        self.error(
            "V0401",
            file,
            e.span,
            "unknown compile-time value",
            "available: target.os, target.arch, build.debug, build.release, build.freestanding, build.hosted, build.test, build.contracts",
        );
        None
    }

    // ----- declarations -------------------------------------------------

    fn new_param(&mut self, name: &str, span: Span) -> ParamId {
        self.p.params.push(GenericParamDef { name: name.to_string(), bounds: Vec::new(), const_ty: None, span });
        ParamId(self.p.params.len() as u32 - 1)
    }

    fn declare_generics(&mut self, generics: &[ast::GenericParam]) -> Vec<ParamId> {
        generics.iter().map(|g| self.new_param(&g.name.name, g.name.span)).collect()
    }

    fn module_path(&self, m: ModuleId, name: &str) -> String {
        let module = &self.p.modules[m.0 as usize].name;
        let module = module.split("::").last().unwrap_or(module);
        format!("{module}.{name}")
    }

    fn define(&mut self, m: ModuleId, file: FileId, name: &ast::Ident, symbol: Symbol, vis: Vis) {
        if BUILTIN_TYPES.contains(&name.name.as_str()) {
            self.error("V0503", file, name.span, format!("`{}` is a built-in type name", name.name), "choose another name");
            return;
        }
        let module = &mut self.p.modules[m.0 as usize];
        if module.items.contains_key(&name.name) {
            self.error("V0504", file, name.span, format!("`{}` is defined more than once in this module", name.name), "duplicate definition");
            return;
        }
        module.items.insert(name.name.clone(), (symbol, vis));
    }

    fn declare_module(&mut self, m: ModuleId) {
        let asts = std::mem::take(&mut self.p.modules[m.0 as usize].asts);
        let files = self.p.modules[m.0 as usize].files.clone();
        for (fi, file) in asts.iter().enumerate() {
            for (ii, item) in file.items.iter().enumerate() {
                self.declare_item(m, files[fi], fi as u32, ii as u32, item);
            }
        }
        self.p.modules[m.0 as usize].asts = asts;
    }

    fn blank_func(&self, name: &str, path: String, m: ModuleId, file: FileId, span: Span, kind: FuncKind) -> FuncDef {
        FuncDef {
            name: name.to_string(),
            path,
            module: m,
            file,
            span,
            kind,
            owner: None,
            iface: None,
            generics: Vec::new(),
            receiver: None,
            self_ty: None,
            params: Vec::new(),
            ret: VOID,
            error: None,
            is_extern: false,
            is_export: false,
            is_unsafe: false,
            symbol: None,
            public: false,
            tactics: Vec::new(),
            locals: Vec::new(),
            body: None,
            effects: Effects::default(),
            doc: None,
            checked: false,
            ast: None,
            test_name: None,
            moved_locals: Vec::new(),
            impl_of: None,
        }
    }

    fn push_func(&mut self, f: FuncDef) -> FuncId {
        self.p.funcs.push(f);
        FuncId(self.p.funcs.len() as u32 - 1)
    }

    fn declare_item(&mut self, m: ModuleId, file: FileId, fi: u32, ii: u32, item: &ast::Item) {
        let public = item.vis == Vis::Public;
        let aref = AstRef { module: m, file_index: fi, item: ii, member: None, sub: None };
        match &item.kind {
            ItemKind::Func(f) => {
                let mut def = self.blank_func(&f.name.name, self.module_path(m, &f.name.name), m, file, f.span, FuncKind::Normal);
                def.public = public;
                def.doc = item.doc.clone();
                def.ast = Some(aref);
                def.generics = self.declare_generics(&f.generics);
                let id = self.push_func(def);
                self.define(m, file, &f.name, Symbol::Func(id), item.vis);
            }
            ItemKind::Test { name, .. } => {
                let mut def = self.blank_func("test", format!("{}::test", self.p.modules[m.0 as usize].name), m, file, item.span, FuncKind::Test);
                def.ast = Some(aref);
                def.test_name = Some(name.clone());
                let id = self.push_func(def);
                if Some(m) == self.p.entry_module
                    || self.p.modules[m.0 as usize].package == self.p.modules[self.p.entry_module.map_or(0, |e| e.0 as usize)].package
                {
                    self.p.tests.push(id);
                }
            }
            ItemKind::Type(t) => {
                let generics = self.declare_generics(&t.generics);
                let kind = match &t.kind {
                    ast::TypeDeclKind::Distinct(_) => AdtKind::Distinct(ERROR),
                    _ => AdtKind::Struct,
                };
                let id = AdtId(self.p.adts.len() as u32);
                self.p.adts.push(AdtDef {
                    name: t.name.name.clone(),
                    path: self.module_path(m, &t.name.name),
                    module: m,
                    file,
                    span: t.name.span,
                    kind,
                    generics,
                    fields: Vec::new(),
                    components: Vec::new(),
                    variants: Vec::new(),
                    methods: HashMap::new(),
                    properties: Vec::new(),
                    init: None,
                    deinit: None,
                    is_extern: t.is_extern,
                    public,
                    doc: item.doc.clone(),
                    requires: Vec::new(),
                });
                self.define(m, file, &t.name, Symbol::Adt(id), item.vis);
                self.declare_members(m, file, aref, id, &t.members);
            }
            ItemKind::Enum(e) => {
                let generics = self.declare_generics(&e.generics);
                let id = AdtId(self.p.adts.len() as u32);
                self.p.adts.push(AdtDef {
                    name: e.name.name.clone(),
                    path: self.module_path(m, &e.name.name),
                    module: m,
                    file,
                    span: e.name.span,
                    kind: AdtKind::Enum { repr: I32, has_payload: e.variants.iter().any(|v| !v.fields.is_empty()) },
                    generics,
                    fields: Vec::new(),
                    components: Vec::new(),
                    variants: Vec::new(),
                    methods: HashMap::new(),
                    properties: Vec::new(),
                    init: None,
                    deinit: None,
                    is_extern: false,
                    public,
                    doc: item.doc.clone(),
                    requires: Vec::new(),
                });
                self.define(m, file, &e.name, Symbol::Adt(id), item.vis);
                self.declare_members(m, file, aref, id, &e.members);
            }
            ItemKind::Interface(i) => {
                let generics = self.declare_generics(&i.generics);
                let self_param = self.new_param("Self", i.name.span);
                let id = IfaceId(self.p.ifaces.len() as u32);
                self.p.params[self_param.0 as usize].bounds.push(id);
                let mut methods = Vec::new();
                let defaults: Vec<bool> = i.methods.iter().map(|f| f.body.is_some()).collect();
                for (mi, f) in i.methods.iter().enumerate() {
                    let mut def = self.blank_func(
                        &f.name.name,
                        format!("{}.{}", i.name.name, f.name.name),
                        m,
                        file,
                        f.span,
                        if f.flags.is_static { FuncKind::Static } else { FuncKind::InterfaceMethod },
                    );
                    def.iface = Some(id);
                    def.public = true;
                    def.generics = self.declare_generics(&f.generics);
                    def.ast = Some(AstRef { member: Some(mi as u32), ..aref });
                    methods.push(self.push_func(def));
                }
                self.p.ifaces.push(IfaceDef {
                    defaults,
                    name: i.name.name.clone(),
                    path: self.module_path(m, &i.name.name),
                    module: m,
                    span: i.name.span,
                    generics,
                    self_param,
                    methods,
                    public,
                    doc: item.doc.clone(),
                });
                self.define(m, file, &i.name, Symbol::Iface(id), item.vis);
            }
            ItemKind::Impl(imp) => {
                let generics = self.declare_generics(&imp.generics);
                let id = ImplId(self.p.impls.len() as u32);
                let mut methods = HashMap::new();
                for (mi, f) in imp.methods.iter().enumerate() {
                    let mut def = self.blank_func(
                        &f.name.name,
                        format!("impl.{}", f.name.name),
                        m,
                        file,
                        f.span,
                        if f.flags.is_static { FuncKind::Static } else { FuncKind::Method },
                    );
                    def.public = true;
                    def.generics = self.declare_generics(&f.generics);
                    def.impl_of = Some(id);
                    def.ast = Some(AstRef { member: Some(mi as u32), ..aref });
                    let fid = self.push_func(def);
                    if methods.insert(f.name.name.clone(), fid).is_some() {
                        self.error("V0504", file, f.name.span, format!("method `{}` is defined twice in this impl", f.name.name), "duplicate");
                    }
                }
                self.p.impls.push(ImplDef { iface: IfaceId(u32::MAX), iface_args: Vec::new(), target: ERROR, generics, methods, module: m, span: item.span });
                let _ = id;
            }
            ItemKind::Alias { name, generics, .. } => {
                let generics = self.declare_generics(generics);
                let id = self.p.aliases.len() as u32;
                self.p.aliases.push(AliasDef { name: name.name.clone(), module: m, generics, ty: None, ast: (fi, ii, None), resolving: false, public });
                self.define(m, file, name, Symbol::Alias(id), item.vis);
            }
            ItemKind::Const { name, .. } | ItemKind::Var { name, .. } => {
                let mutable = matches!(item.kind, ItemKind::Var { .. });
                let id = GlobalId(self.p.globals.len() as u32);
                self.p.globals.push(GlobalDef {
                    name: name.name.clone(),
                    path: self.module_path(m, &name.name),
                    ty: ERROR,
                    module: m,
                    span: name.span,
                    value: None,
                    init: None,
                    init_span: None,
                    mutable,
                    public,
                    doc: item.doc.clone(),
                });
                self.define(m, file, name, Symbol::Global(id), item.vis);
            }
            ItemKind::StaticAssert { .. } => {}
            ItemKind::Compile(_) | ItemKind::CompileWhen { .. } => unreachable!("expanded earlier"),
        }
    }

    fn declare_members(&mut self, m: ModuleId, file: FileId, aref: AstRef, adt: AdtId, members: &[ast::Member]) {
        let type_name = self.p.adts[adt.0 as usize].name.clone();
        for (mi, member) in members.iter().enumerate() {
            let mref = AstRef { member: Some(mi as u32), ..aref };
            let public = member.vis != Vis::Private;
            match &member.kind {
                MemberKind::Method(f) => {
                    let kind = if f.flags.is_static { FuncKind::Static } else { FuncKind::Method };
                    let mut def = self.blank_func(&f.name.name, format!("{type_name}.{}", f.name.name), m, file, f.span, kind);
                    def.owner = Some(adt);
                    def.public = public;
                    def.doc = member.doc.clone();
                    def.generics = self.declare_generics(&f.generics);
                    def.ast = Some(mref);
                    let id = self.push_func(def);
                    let adt_def = &mut self.p.adts[adt.0 as usize];
                    if adt_def.methods.insert(f.name.name.clone(), id).is_some() {
                        self.error("V0504", file, f.name.span, format!("method `{}` is defined twice", f.name.name), "duplicate");
                    }
                }
                MemberKind::Init(f) => {
                    let mut def = self.blank_func("init", format!("{type_name}.init"), m, file, f.span, FuncKind::Init);
                    def.owner = Some(adt);
                    def.public = public;
                    def.doc = member.doc.clone();
                    def.ast = Some(mref);
                    let id = self.push_func(def);
                    if self.p.adts[adt.0 as usize].init.replace(id).is_some() {
                        self.error("V0504", file, member.span, "a type has at most one `init`", "second `init`")
                            .help("give the other constructor a name: `static func from_parts(...) -> Self`");
                    }
                }
                MemberKind::Deinit(_) => {
                    let mut def = self.blank_func("deinit", format!("{type_name}.deinit"), m, file, member.span, FuncKind::Deinit);
                    def.owner = Some(adt);
                    def.ast = Some(mref);
                    def.receiver = Some(ParamMode::Mut);
                    let id = self.push_func(def);
                    if self.p.adts[adt.0 as usize].deinit.replace(id).is_some() {
                        self.error("V0504", file, member.span, "a type has at most one `deinit`", "second `deinit`");
                    }
                }
                MemberKind::Property { name, get, set, .. } => {
                    let mut getter = None;
                    let mut setter = None;
                    if get.is_some() {
                        let mut def =
                            self.blank_func(&format!("get_{}", name.name), format!("{type_name}.{}", name.name), m, file, member.span, FuncKind::Getter);
                        def.owner = Some(adt);
                        def.public = public;
                        def.ast = Some(AstRef { sub: Some(0), ..mref });
                        getter = Some(self.push_func(def));
                    }
                    if set.is_some() {
                        let mut def =
                            self.blank_func(&format!("set_{}", name.name), format!("{type_name}.{}", name.name), m, file, member.span, FuncKind::Setter);
                        def.owner = Some(adt);
                        def.public = public;
                        def.receiver = Some(ParamMode::Mut);
                        def.ast = Some(AstRef { sub: Some(1), ..mref });
                        setter = Some(self.push_func(def));
                    }
                    self.p.adts[adt.0 as usize].properties.push(PropertyDef { name: name.name.clone(), ty: ERROR, getter, setter });
                }
                MemberKind::Field { .. } => {}
            }
        }
    }

    fn resolve_imports(&mut self, m: ModuleId) {
        let asts = std::mem::take(&mut self.p.modules[m.0 as usize].asts);
        let files = self.p.modules[m.0 as usize].files.clone();
        let package = self.p.modules[m.0 as usize].package.clone();
        for (fi, file) in asts.iter().enumerate() {
            for u in &file.uses {
                let path = u.path.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(".");
                let target = self.find_module(&path, &package);
                let Some(target) = target else { continue };
                if u.names.is_empty() {
                    let bind = u.alias.as_ref().unwrap_or(u.path.last().unwrap());
                    let imports = &mut self.p.modules[m.0 as usize].imports;
                    if let Some(prev) = imports.insert(bind.name.clone(), Symbol::Module(target)) {
                        if prev != Symbol::Module(target) {
                            self.error("V0505", files[fi], bind.span, format!("`{}` is already imported", bind.name), "name already used")
                                .help("import it under another name with `as`");
                        }
                    }
                } else {
                    for name in &u.names {
                        let item = self.p.modules[target.0 as usize].items.get(&name.name).copied();
                        match item {
                            Some((symbol, vis)) => {
                                if !self.visible(vis, target, m) {
                                    self.error(
                                        "V0506",
                                        files[fi],
                                        name.span,
                                        format!(
                                            "`{}` is not visible outside module `{}`",
                                            name.name,
                                            self.p.modules[target.0 as usize].name.rsplit("::").next().unwrap_or_default()
                                        ),
                                        "not visible here",
                                    );
                                }
                                self.p.modules[m.0 as usize].imports.insert(name.name.clone(), symbol);
                            }
                            None => {
                                let candidates: Vec<String> = self.p.modules[target.0 as usize].items.keys().cloned().collect();
                                let hint = suggest(&name.name, candidates.iter().map(|s| s.as_str())).map(|s| s.to_string());
                                let d = self.error("V0507", files[fi], name.span, format!("module `{path}` has no item `{}`", name.name), "not found");
                                if let Some(h) = hint {
                                    d.help.push(format!("did you mean `{h}`?"));
                                }
                            }
                        }
                    }
                }
            }
        }
        self.p.modules[m.0 as usize].asts = asts;
    }

    fn find_module(&self, path: &str, package: &str) -> Option<ModuleId> {
        let local = format!("{package}::{path}");
        self.p.modules.iter().position(|m| m.name == local).or_else(|| self.p.modules.iter().position(|m| m.name == path)).map(|i| ModuleId(i as u32))
    }

    /// Whether an item with visibility `vis` declared in `owner` is visible from `from`.
    pub fn visible(&self, vis: Vis, owner: ModuleId, from: ModuleId) -> bool {
        match vis {
            Vis::Public => true,
            Vis::Private => owner == from,
            Vis::Default | Vis::Internal => self.p.modules[owner.0 as usize].package == self.p.modules[from.0 as usize].package,
        }
    }

    fn find_lang_items(&mut self) {
        let Some(core) = self.p.prelude else { return };
        let items = self.p.modules[core.0 as usize].items.clone();
        let iface = |name: &str| match items.get(name) {
            Some((Symbol::Iface(i), _)) => Some(*i),
            _ => None,
        };
        let adt = |name: &str| match items.get(name) {
            Some((Symbol::Adt(a), _)) => Some(*a),
            _ => None,
        };
        self.p.lang = LangItems {
            string: adt("String"),
            formatter: adt("Formatter"),
            display: iface("Display"),
            as_span: iface("AsSpan"),
            as_str: iface("AsStr"),
            index: iface("Index"),
            iterator: iface("Iterator"),
            eq: iface("Eq"),
            ord: iface("Ord"),
            numeric: iface("Numeric"),
            integer: iface("Integer"),
            float: iface("Float"),
            copy: iface("Copy"),
            send: iface("Send"),
            string_concat: match items.get("concat") {
                Some((Symbol::Func(f), _)) => Some(*f),
                _ => None,
            },
        };
    }

    // ----- name lookup -----------------------------------------------------

    /// Looks a name up in a module's scope: its items, its imports, then the prelude.
    pub fn lookup(&self, m: ModuleId, name: &str) -> Option<Symbol> {
        let module = &self.p.modules[m.0 as usize];
        if let Some((s, _)) = module.items.get(name) {
            return Some(*s);
        }
        if let Some(s) = module.imports.get(name) {
            return Some(*s);
        }
        if let Some(core) = self.p.prelude {
            if let Some((s, vis)) = self.p.modules[core.0 as usize].items.get(name) {
                if *vis == Vis::Public {
                    return Some(*s);
                }
            }
        }
        None
    }

    pub fn names_in_scope(&self, m: ModuleId) -> Vec<String> {
        let module = &self.p.modules[m.0 as usize];
        let mut names: Vec<String> = module.items.keys().chain(module.imports.keys()).cloned().collect();
        if let Some(core) = self.p.prelude {
            names.extend(self.p.modules[core.0 as usize].items.iter().filter(|(_, (_, v))| *v == Vis::Public).map(|(k, _)| k.clone()));
        }
        names
    }

    /// Looks `name` up inside module `m` as a member access `m.name`.
    pub fn module_member(&self, m: ModuleId, name: &str, from: ModuleId) -> Option<Result<Symbol, Vis>> {
        let module = &self.p.modules[m.0 as usize];
        let (s, vis) = module.items.get(name)?;
        if self.visible(*vis, m, from) { Some(Ok(*s)) } else { Some(Err(*vis)) }
    }

    // ----- types -----------------------------------------------------------

    pub fn resolve_type(&mut self, t: &ast::TypeExpr, scope: &TypeScope) -> TyId {
        match &t.kind {
            TypeExprKind::SelfType => match scope.self_ty {
                Some(s) => s,
                None => {
                    self.error("V0508", scope.file, t.span, "`Self` is only available inside a type, interface or impl", "no `Self` here");
                    ERROR
                }
            },
            TypeExprKind::Optional(inner) => {
                let inner = self.resolve_type(inner, scope);
                if matches!(self.p.types.kind(inner), TyKind::Optional(_)) {
                    self.error("V0201", scope.file, t.span, "nested optional types are not allowed", "`T??`")
                        .help("use a single `T?`, or an enum to distinguish the cases");
                }
                self.p.types.optional(inner)
            }
            TypeExprKind::Func { params, ret } => {
                let ps = params.iter().map(|p| self.resolve_type(p, scope)).collect();
                let r = ret.as_ref().map_or(VOID, |r| self.resolve_type(r, scope));
                self.p.types.intern(TyKind::Func(ps, r))
            }
            TypeExprKind::Array { elem, len } => {
                let elem = self.resolve_type(elem, scope);
                match self.const_len(len, scope) {
                    Some(len) => self.p.types.intern(TyKind::Array(elem, len)),
                    None => ERROR,
                }
            }
            TypeExprKind::Path { path, args } => self.resolve_path_type(path, args.as_deref(), scope, t.span),
        }
    }

    fn resolve_path_type(&mut self, path: &[ast::Ident], args: Option<&[TypeArg]>, scope: &TypeScope, span: Span) -> TyId {
        let file = scope.file;
        if path.len() == 1 {
            let name = path[0].name.as_str();
            if let Some(p) = scope.generics.get(name) {
                let p = *p;
                if self.p.params[p.0 as usize].const_ty.is_some() {
                    self.error("V0509", file, span, format!("`{name}` is a constant parameter, not a type"), "expected a type");
                    return ERROR;
                }
                let base = self.p.types.intern(TyKind::Param(p));
                return self.apply_array_args(base, args, scope, span);
            }
            if let Some(t) = self.builtin_type(name, args, scope, span) {
                return t;
            }
        }
        let Some(module) = scope.module else { return ERROR };
        let symbol = self.lookup_path_symbol(module, path, file);
        match symbol {
            Some(Symbol::Adt(a)) => {
                let generics = self.p.adts[a.0 as usize].generics.clone();
                if generics.is_empty() {
                    let base = self.p.types.intern(TyKind::Adt(a, Vec::new()));
                    return self.apply_array_args(base, args, scope, span);
                }
                let Some(args) = args else {
                    if scope.self_ty.is_some_and(|s| matches!(self.p.types.kind(s), TyKind::Adt(sa, _) if *sa == a)) {
                        return scope.self_ty.unwrap();
                    }
                    let an = self.p.adts[a.0 as usize].name.clone();
                    self.error("V0202", file, span, format!("`{an}` needs {} generic argument(s)", generics.len()), "missing generic arguments")
                        .help(format!("write `{an}[...]`"));
                    return ERROR;
                };
                match self.generic_args(&generics, args, scope, span) {
                    Some(gargs) => {
                        let ty = self.p.types.intern(TyKind::Adt(a, gargs));
                        self.pending_bounds.push((ty, file, span));
                        ty
                    }
                    None => ERROR,
                }
            }
            Some(Symbol::Alias(id)) => {
                let generics = self.p.aliases[id as usize].generics.clone();
                let Some(base) = self.alias_type(id) else { return ERROR };
                if generics.is_empty() {
                    return self.apply_array_args(base, args, scope, span);
                }
                let Some(args) = args else {
                    self.error("V0202", file, span, "this alias needs generic arguments", "missing generic arguments");
                    return ERROR;
                };
                match self.generic_args(&generics, args, scope, span) {
                    Some(gargs) => {
                        let subst: HashMap<ParamId, GArg> = generics.into_iter().zip(gargs).collect();
                        self.p.types.subst(base, &subst)
                    }
                    None => ERROR,
                }
            }
            Some(Symbol::Iface(i)) => {
                let n = self.p.ifaces[i.0 as usize].name.clone();
                self.error("V0509", file, span, format!("`{n}` is an interface, not a type"), "expected a type")
                    .help(format!("use a generic parameter `T: {n}` for static dispatch, or `dyn[{n}]` for dynamic dispatch"));
                ERROR
            }
            Some(_) => {
                self.error("V0509", file, span, format!("`{}` is not a type", path_text(path)), "expected a type");
                ERROR
            }
            None => ERROR,
        }
    }

    fn apply_array_args(&mut self, base: TyId, args: Option<&[TypeArg]>, scope: &TypeScope, span: Span) -> TyId {
        let Some(args) = args else { return base };
        if args.len() != 1 {
            self.error("V0202", scope.file, span, "this type takes no generic arguments", "unexpected arguments").help("an array type has one length: `T[N]`");
            return ERROR;
        }
        let len = match &args[0] {
            TypeArg::Expr(e) => self.const_len(e, scope),
            TypeArg::Type(t) => match &t.kind {
                TypeExprKind::Path { path, args: None } if path.len() == 1 => {
                    let e = ast::Expr { kind: ast::ExprKind::Ident(path[0].name.clone()), span: t.span };
                    self.const_len(&e, scope)
                }
                _ => {
                    self.error("V0202", scope.file, t.span, "array length must be a constant", "not a constant");
                    None
                }
            },
        };
        match len {
            Some(len) => self.p.types.intern(TyKind::Array(base, len)),
            None => ERROR,
        }
    }

    fn builtin_type(&mut self, name: &str, args: Option<&[TypeArg]>, scope: &TypeScope, span: Span) -> Option<TyId> {
        let simple = match name {
            "bool" => Some(BOOL),
            "char" => Some(CHAR),
            "str" => Some(STR),
            "string" => Some(STR),
            "int" => Some(I64),
            "float" => Some(F64),
            "void" => Some(VOID),
            "never" => Some(NEVER),
            "f32" => Some(F32),
            "f64" => Some(F64),
            _ => IntTy::from_name(name).map(|i| self.p.types.int(i)),
        };
        if let Some(t) = simple {
            return Some(self.apply_array_args(t, args, scope, span));
        }
        let wrapper = matches!(name, "span" | "ptr" | "ref" | "task" | "dyn");
        if !wrapper {
            return None;
        }
        let Some(args) = args else {
            self.error("V0202", scope.file, span, format!("`{name}` needs a type argument"), format!("write `{name}[T]`"));
            return Some(ERROR);
        };
        if args.len() != 1 {
            self.error("V0202", scope.file, span, format!("`{name}` takes exactly one type argument"), "wrong number of arguments");
            return Some(ERROR);
        }
        if name == "dyn" {
            let iface = match &args[0] {
                TypeArg::Type(ast::TypeExpr { kind: TypeExprKind::Path { path, .. }, .. }) => {
                    scope.module.and_then(|m| self.lookup_path_symbol(m, path, scope.file))
                }
                _ => None,
            };
            return Some(match iface {
                Some(Symbol::Iface(i)) => self.p.types.intern(TyKind::Dyn(i)),
                _ => {
                    self.error("V0509", scope.file, span, "`dyn` needs an interface", "expected an interface name");
                    ERROR
                }
            });
        }
        let inner = match &args[0] {
            TypeArg::Type(t) => self.resolve_type(t, scope),
            TypeArg::Expr(e) => match self.expr_as_type(e, scope) {
                Some(t) => t,
                None => {
                    self.error("V0509", scope.file, e.span, "expected a type", "not a type");
                    ERROR
                }
            },
        };
        Some(match name {
            "span" => self.p.types.span(inner),
            "ptr" => self.p.types.ptr(inner),
            "ref" => self.p.types.reference(inner),
            _ => self.p.types.intern(TyKind::Task(inner)),
        })
    }

    /// Interprets an expression written in a type position (`alloc[u8]`, `sizeof[Vector[f32, 3]]`).
    pub fn expr_as_type(&mut self, e: &ast::Expr, scope: &TypeScope) -> Option<TyId> {
        let texpr = expr_to_type_expr(e)?;
        Some(self.resolve_type(&texpr, scope))
    }

    fn lookup_path_symbol(&mut self, module: ModuleId, path: &[ast::Ident], file: FileId) -> Option<Symbol> {
        let first = &path[0];
        let Some(mut symbol) = self.lookup(module, &first.name) else {
            let names = self.names_in_scope(module);
            let hint = suggest(&first.name, names.iter().map(|s| s.as_str()).chain(BUILTIN_TYPES.iter().copied())).map(|s| s.to_string());
            let d = self.error("V0510", file, first.span, format!("cannot find type `{}` in this scope", first.name), "not found");
            if let Some(h) = hint {
                d.help.push(format!("did you mean `{h}`?"));
            }
            return None;
        };
        for seg in &path[1..] {
            match symbol {
                Symbol::Module(m) => match self.module_member(m, &seg.name, module) {
                    Some(Ok(s)) => symbol = s,
                    Some(Err(_)) => {
                        self.error("V0506", file, seg.span, format!("`{}` is private", seg.name), "not visible here");
                        return None;
                    }
                    None => {
                        self.error("V0507", file, seg.span, format!("module `{}` has no item `{}`", self.p.modules[m.0 as usize].name, seg.name), "not found");
                        return None;
                    }
                },
                _ => {
                    self.error("V0509", file, seg.span, format!("`{}` is not a module", path_text(path)), "cannot look inside");
                    return None;
                }
            }
        }
        Some(symbol)
    }

    fn generic_args(&mut self, generics: &[ParamId], args: &[TypeArg], scope: &TypeScope, span: Span) -> Option<Vec<GArg>> {
        if generics.len() != args.len() {
            self.error(
                "V0202",
                scope.file,
                span,
                format!("expected {} generic argument(s), found {}", generics.len(), args.len()),
                "wrong number of generic arguments",
            );
            return None;
        }
        let mut out = Vec::new();
        for (p, arg) in generics.iter().zip(args) {
            let is_const = self.p.params[p.0 as usize].const_ty.is_some();
            if is_const {
                let expr = match arg {
                    TypeArg::Expr(e) => e.clone(),
                    TypeArg::Type(t) => match type_expr_to_expr(t) {
                        Some(e) => e,
                        None => {
                            self.error("V0202", scope.file, t.span, "expected a constant", "not a constant");
                            return None;
                        }
                    },
                };
                match self.const_len(&expr, scope)? {
                    Len::Known(v) => out.push(GArg::Const(v as i128)),
                    Len::Param(q) => out.push(GArg::ConstParam(q)),
                }
            } else {
                let t = match arg {
                    TypeArg::Type(t) => self.resolve_type(t, scope),
                    TypeArg::Expr(e) => match self.expr_as_type(e, scope) {
                        Some(t) => t,
                        None => {
                            self.error("V0202", scope.file, e.span, "expected a type argument", "not a type");
                            return None;
                        }
                    },
                };
                if t != ERROR && self.p.is_view(t) {
                    self.error("V0301", scope.file, span, format!("`{}` borrows memory and cannot be a generic argument", self.p.ty_name(t)), "view type")
                        .help("store owned data instead (for example `String` instead of `str`)");
                }
                out.push(GArg::Ty(t));
            }
        }
        Some(out)
    }

    /// Evaluates an array length or const generic argument.
    pub fn const_len(&mut self, e: &ast::Expr, scope: &TypeScope) -> Option<Len> {
        if let ast::ExprKind::Ident(name) = &e.kind {
            if let Some(p) = scope.generics.get(name) {
                if self.p.params[p.0 as usize].const_ty.is_some() {
                    return Some(Len::Param(*p));
                }
            }
        }
        match self.const_int(e, scope) {
            Some(v) if (0..=(u32::MAX as i128) * 16).contains(&v) => Some(Len::Known(v as u64)),
            Some(_) => {
                self.error("V0402", scope.file, e.span, "array length out of range", "must be between 0 and 2^36");
                None
            }
            None => None,
        }
    }

    /// Integer constant expressions in types: literals, constants, arithmetic, `sizeof`.
    pub fn const_int(&mut self, e: &ast::Expr, scope: &TypeScope) -> Option<i128> {
        use ast::ExprKind as E;
        match &e.kind {
            E::Int(v) => Some(*v as i128),
            E::Unary(ast::UnOp::Neg, inner) => self.const_int(inner, scope).map(|v| -v),
            E::Binary(op, a, b) => {
                let a = self.const_int(a, scope)?;
                let b = self.const_int(b, scope)?;
                let r = match op {
                    ast::BinOp::Add => a.checked_add(b),
                    ast::BinOp::Sub => a.checked_sub(b),
                    ast::BinOp::Mul => a.checked_mul(b),
                    ast::BinOp::Div if b != 0 => Some(a / b),
                    ast::BinOp::Rem if b != 0 => Some(a % b),
                    ast::BinOp::Shl if (0..64).contains(&b) => Some(a << b),
                    ast::BinOp::Shr if (0..64).contains(&b) => Some(a >> b),
                    ast::BinOp::BitAnd => Some(a & b),
                    ast::BinOp::BitOr => Some(a | b),
                    _ => None,
                };
                if r.is_none() {
                    self.error("V0402", scope.file, e.span, "invalid constant arithmetic", "overflow, division by zero or unsupported operator");
                }
                r
            }
            E::Ident(name) => {
                let module = scope.module?;
                match self.lookup(module, name) {
                    Some(Symbol::Global(g)) => self.global_const_int(g, scope.file, e.span),
                    _ => {
                        self.error("V0402", scope.file, e.span, format!("`{name}` is not a constant"), "expected a constant expression");
                        None
                    }
                }
            }
            E::Index(base, args) if matches!(&base.kind, E::Ident(n) if n == "sizeof" || n == "alignof") && args.len() == 1 => {
                let ty = self.expr_as_type(&args[0], scope)?;
                let is_size = matches!(&base.kind, E::Ident(n) if n == "sizeof");
                let layout = layout::layout_of(self.p, ty)?;
                Some(if is_size { layout.size as i128 } else { layout.align as i128 })
            }
            _ => {
                self.error("V0402", scope.file, e.span, "expected a constant expression", "not constant");
                None
            }
        }
    }

    fn global_const_int(&mut self, g: GlobalId, file: FileId, span: Span) -> Option<i128> {
        if let Some(Value::Int(v)) = &self.p.globals[g.0 as usize].value {
            return Some(*v);
        }
        // Evaluate the constant's initializer from its AST.
        let m = self.p.globals[g.0 as usize].module;
        let name = self.p.globals[g.0 as usize].name.clone();
        let mut found = None;
        for f in &self.p.modules[m.0 as usize].asts {
            for item in &f.items {
                if let ItemKind::Const { name: n, value, .. } = &item.kind {
                    if n.name == name {
                        found = Some(value.clone());
                    }
                }
            }
        }
        let Some(value) = found else {
            self.error("V0402", file, span, format!("`{name}` is not a constant"), "expected a constant");
            return None;
        };
        let scope = TypeScope { module: Some(m), file: self.p.modules[m.0 as usize].files[0], ..Default::default() };
        let v = self.const_int(&value, &scope)?;
        Some(v)
    }

    pub fn alias_type(&mut self, id: u32) -> Option<TyId> {
        let alias = &self.p.aliases[id as usize];
        if let Some(t) = alias.ty {
            return Some(t);
        }
        let (fi, ii, _) = alias.ast;
        let m = alias.module;
        let file = self.p.modules[m.0 as usize].files[fi as usize];
        if alias.resolving {
            let span = match &self.p.modules[m.0 as usize].asts[fi as usize].items[ii as usize].kind {
                ItemKind::Alias { name, .. } => name.span,
                _ => Span::default(),
            };
            self.error("V0511", file, span, format!("alias `{}` refers to itself", alias.name), "cyclic alias");
            return None;
        }
        self.p.aliases[id as usize].resolving = true;
        let (texpr, generic_asts) = match &self.p.modules[m.0 as usize].asts[fi as usize].items[ii as usize].kind {
            ItemKind::Alias { ty, generics, .. } => (ty.clone(), generics.clone()),
            _ => unreachable!(),
        };
        let generics = self.p.aliases[id as usize].generics.clone();
        let mut scope = TypeScope { module: Some(m), file, ..Default::default() };
        self.bind_generics(&generics, &generic_asts, &mut scope);
        let ty = self.resolve_type(&texpr, &scope);
        self.p.aliases[id as usize].resolving = false;
        self.p.aliases[id as usize].ty = Some(ty);
        Some(ty)
    }

    /// Puts generic parameters into `scope` and resolves their bounds.
    pub fn bind_generics(&mut self, ids: &[ParamId], asts: &[ast::GenericParam], scope: &mut TypeScope) {
        for (id, g) in ids.iter().zip(asts) {
            scope.generics.insert(g.name.name.clone(), *id);
        }
        for (id, g) in ids.iter().zip(asts) {
            match &g.kind {
                GenericKind::Const(t) => {
                    let ty = self.resolve_type(t, scope);
                    self.p.params[id.0 as usize].const_ty = Some(ty);
                }
                GenericKind::Type(bounds) => {
                    let mut resolved = Vec::new();
                    for b in bounds {
                        let symbol = match &b.kind {
                            TypeExprKind::Path { path, .. } => scope.module.and_then(|m| self.lookup_path_symbol(m, path, scope.file)),
                            _ => None,
                        };
                        match symbol {
                            Some(Symbol::Iface(i)) => resolved.push(i),
                            Some(_) => {
                                self.error("V0512", scope.file, b.span, "a bound must be an interface", "not an interface");
                            }
                            None => {}
                        }
                    }
                    self.p.params[id.0 as usize].bounds = resolved;
                }
            }
        }
    }

    // ----- signatures ------------------------------------------------------

    fn signatures(&mut self, m: ModuleId) {
        let asts = std::mem::take(&mut self.p.modules[m.0 as usize].asts);
        let files = self.p.modules[m.0 as usize].files.clone();
        for (fi, file_ast) in asts.iter().enumerate() {
            let file = files[fi];
            for (ii, item) in file_ast.items.iter().enumerate() {
                self.item_signature(m, file, fi as u32, ii as u32, item);
            }
        }
        self.p.modules[m.0 as usize].asts = asts;
    }

    fn symbol_of_item(&self, m: ModuleId, name: &str) -> Option<Symbol> {
        self.p.modules[m.0 as usize].items.get(name).map(|(s, _)| *s)
    }

    fn item_signature(&mut self, m: ModuleId, file: FileId, _fi: u32, ii: u32, item: &ast::Item) {
        let base_scope = TypeScope { module: Some(m), file, ..Default::default() };
        match &item.kind {
            ItemKind::Func(f) => {
                let Some(Symbol::Func(id)) = self.symbol_of_item(m, &f.name.name) else { return };
                self.func_signature(id, f, &base_scope, None);
            }
            ItemKind::Test { .. } => {}
            ItemKind::Type(t) => {
                let Some(Symbol::Adt(id)) = self.symbol_of_item(m, &t.name.name) else { return };
                self.type_signature(id, t, &base_scope);
            }
            ItemKind::Enum(e) => {
                let Some(Symbol::Adt(id)) = self.symbol_of_item(m, &e.name.name) else { return };
                self.enum_signature(id, e, &base_scope);
            }
            ItemKind::Interface(i) => {
                let Some(Symbol::Iface(id)) = self.symbol_of_item(m, &i.name.name) else { return };
                let def = self.p.ifaces[id.0 as usize].clone();
                let mut scope = base_scope.clone();
                self.bind_generics(&def.generics, &i.generics, &mut scope);
                let self_ty = self.p.types.intern(TyKind::Param(def.self_param));
                scope.self_ty = Some(self_ty);
                for (f, fid) in i.methods.iter().zip(&def.methods) {
                    self.func_signature(*fid, f, &scope, Some(self_ty));
                    if f.body.is_none() && f.receiver.is_none() && !f.flags.is_static {
                        // Interface methods without a body declare their receiver mode explicitly.
                        self.p.funcs[fid.0 as usize].receiver = Some(ParamMode::Borrow);
                    }
                }
            }
            ItemKind::Impl(imp) => {
                let impl_index = self.p.impls.iter().enumerate().filter(|(_, d)| d.module == m && d.span == item.span).map(|(i, _)| i).next();
                let Some(impl_index) = impl_index else { return };
                let generics = self.p.impls[impl_index].generics.clone();
                let mut scope = base_scope.clone();
                self.bind_generics(&generics, &imp.generics, &mut scope);
                let target = self.resolve_type(&imp.target, &scope);
                scope.self_ty = Some(target);
                let (iface, iface_args) = match &imp.interface.kind {
                    TypeExprKind::Path { path, args } => match self.lookup_path_symbol(m, path, file) {
                        Some(Symbol::Iface(i)) => {
                            let ig = self.p.ifaces[i.0 as usize].generics.clone();
                            let args = match args {
                                Some(a) => self.generic_args(&ig, a, &scope, imp.interface.span).unwrap_or_default(),
                                None if ig.is_empty() => Vec::new(),
                                None => {
                                    self.error("V0202", file, imp.interface.span, "this interface needs generic arguments", "missing arguments");
                                    Vec::new()
                                }
                            };
                            (i, args)
                        }
                        Some(_) => {
                            self.error("V0512", file, imp.interface.span, "`impl` needs an interface", "not an interface");
                            return;
                        }
                        None => return,
                    },
                    _ => {
                        self.error("V0512", file, imp.interface.span, "`impl` needs an interface", "not an interface");
                        return;
                    }
                };
                let markers = [self.p.lang.eq, self.p.lang.ord, self.p.lang.numeric, self.p.lang.integer, self.p.lang.float, self.p.lang.copy];
                if markers.contains(&Some(iface)) {
                    self.error(
                        "V0513",
                        file,
                        imp.interface.span,
                        format!("`{}` is implemented by the compiler", self.p.ifaces[iface.0 as usize].name),
                        "cannot be implemented manually",
                    );
                }
                self.p.impls[impl_index].iface = iface;
                self.p.impls[impl_index].iface_args = iface_args;
                self.p.impls[impl_index].target = target;
                let methods = self.p.impls[impl_index].methods.clone();
                for f in &imp.methods {
                    if let Some(fid) = methods.get(&f.name.name) {
                        self.func_signature(*fid, f, &scope, Some(target));
                        if let Some((a, _)) = self.p.adt_subst(target) {
                            self.p.funcs[fid.0 as usize].owner = Some(a);
                        }
                        let tname = self.p.ty_name(target);
                        self.p.funcs[fid.0 as usize].path = format!("{tname}.{}", f.name.name);
                    }
                }
                let _ = ii;
            }
            ItemKind::Alias { .. } => {}
            ItemKind::Const { name, ty, .. } => {
                let Some(Symbol::Global(g)) = self.symbol_of_item(m, &name.name) else { return };
                if let Some(ty) = ty {
                    let t = self.resolve_type(ty, &base_scope);
                    self.p.globals[g.0 as usize].ty = t;
                }
            }
            ItemKind::Var { name, ty, .. } => {
                let Some(Symbol::Global(g)) = self.symbol_of_item(m, &name.name) else { return };
                let t = self.resolve_type(ty, &base_scope);
                if self.p.is_view(t) && t != STR {
                    self.error("V0301", file, ty.span, "a global variable cannot hold a borrowed view", "view type");
                }
                self.p.globals[g.0 as usize].ty = t;
            }
            _ => {}
        }
    }

    pub fn func_signature(&mut self, id: FuncId, f: &ast::Func, outer: &TypeScope, self_ty: Option<TyId>) {
        let mut scope = outer.clone();
        let generics = self.p.funcs[id.0 as usize].generics.clone();
        self.bind_generics(&generics, &f.generics, &mut scope);
        let file = scope.file;
        let mut params = Vec::new();
        let mut names = HashSet::new();
        let mutated = f.body.as_ref().map(scan_mut_roots).unwrap_or_default();
        for p in &f.params {
            let ty = self.resolve_type(&p.ty, &scope);
            if !names.insert(p.name.name.clone()) {
                self.error("V0504", file, p.name.span, format!("parameter `{}` is declared twice", p.name.name), "duplicate parameter");
            }
            let mut mode = p.mode;
            if mode == ParamMode::Borrow && mutated.contains(&p.name.name) {
                mode = ParamMode::Mut;
            }
            if mode == ParamMode::Mut && matches!(self.p.types.kind(ty), TyKind::Ref(_)) {
                // `mut r: ref[T]` is the same as `mut r: T`.
            }
            params.push(ParamDef { name: p.name.name.clone(), ty, mode, span: p.span });
        }
        let ret = f.ret.as_ref().map_or(VOID, |r| self.resolve_type(r, &scope));
        let error = f.error.as_ref().map(|e| self.resolve_type(e, &scope));
        if let Some(e) = error {
            if self.p.is_view(e) && e != STR {
                self.error("V0301", file, f.error.as_ref().unwrap().span, "an error type cannot be a borrowed view", "view type");
            }
        }
        let tactics = self.tactics(&f.tactics, file, TacticSite::Function);
        let def = &mut self.p.funcs[id.0 as usize];
        let is_method = matches!(def.kind, FuncKind::Method | FuncKind::InterfaceMethod | FuncKind::Getter | FuncKind::Setter | FuncKind::Deinit);
        def.params = params;
        def.ret = ret;
        def.error = error;
        def.tactics = tactics;
        def.is_extern = f.flags.is_extern;
        def.is_export = f.flags.is_export;
        def.is_unsafe = f.flags.is_unsafe || f.flags.is_extern;
        def.symbol = f.flags.symbol.clone();
        if def.kind == FuncKind::Normal && f.flags.is_static {
            def.kind = FuncKind::Static;
        }
        def.self_ty = self_ty.or(scope.self_ty);
        if is_method && def.kind != FuncKind::Static {
            let mut mode = match f.receiver {
                Some((m, _)) => m,
                None => def.receiver.unwrap_or(ParamMode::Borrow),
            };
            if mode == ParamMode::Borrow && mutated.contains("self") {
                mode = ParamMode::Mut;
            }
            def.receiver = Some(mode);
        } else if let Some((_, span)) = f.receiver {
            self.error("V0103", file, span, "`self` is only allowed in methods", "not a method");
        }
        if f.flags.is_extern && f.body.is_some() {
            self.error("V0801", file, f.span, "an `extern` function cannot have a body", "declared here")
                .help("use `export` to define a function callable from C");
        }
        if f.flags.is_extern && !generics.is_empty() {
            self.error("V0801", file, f.span, "an `extern` function cannot be generic", "generic extern");
        }
        if f.flags.is_export && !generics.is_empty() {
            self.error("V0801", file, f.span, "an `export` function cannot be generic", "generic export");
        }
    }

    fn type_signature(&mut self, id: AdtId, t: &ast::TypeDecl, base: &TypeScope) {
        let generics = self.p.adts[id.0 as usize].generics.clone();
        let mut scope = base.clone();
        self.bind_generics(&generics, &t.generics, &mut scope);
        let args = generics
            .iter()
            .map(|g| if self.p.params[g.0 as usize].const_ty.is_some() { GArg::ConstParam(*g) } else { GArg::Ty(self.p.types.intern(TyKind::Param(*g))) })
            .collect();
        let self_ty = self.p.types.intern(TyKind::Adt(id, args));
        scope.self_ty = Some(self_ty);
        let file = scope.file;
        if let ast::TypeDeclKind::Distinct(inner) = &t.kind {
            let inner_ty = self.resolve_type(inner, &scope);
            self.p.adts[id.0 as usize].kind = AdtKind::Distinct(inner_ty);
        }
        let mut components = Vec::new();
        for c in &t.components {
            let ct = self.resolve_type(c, &scope);
            match self.p.types.kind(ct) {
                TyKind::Adt(a, _) if matches!(self.p.adts[a.0 as usize].kind, AdtKind::Struct) => {
                    if *a == id {
                        self.error("V0203", file, c.span, "a type cannot be composed with itself", "recursive composition");
                    } else {
                        components.push(ct);
                    }
                }
                TyKind::Error => {}
                _ => {
                    self.error("V0203", file, c.span, format!("`{}` cannot be used with `with`", self.p.ty_name(ct)), "only structure types can be composed");
                }
            }
        }
        self.p.adts[id.0 as usize].components = components;
        let mut fields: Vec<FieldDef> = Vec::new();
        for member in &t.members {
            match &member.kind {
                MemberKind::Field { name, ty, .. } => {
                    let fty = self.resolve_type(ty, &scope);
                    if fields.iter().any(|f| f.name == name.name) {
                        self.error("V0504", file, name.span, format!("field `{}` is declared twice", name.name), "duplicate field");
                    }
                    if self.p.types.kind(fty) == &TyKind::Adt(id, self.p.adts[id.0 as usize].generics.iter().map(|g| GArg::Ty(TyId(g.0))).collect()) {
                        // Covered by the layout cycle check below.
                    }
                    if matches!(self.p.types.kind(fty), TyKind::Ref(_)) {
                        self.error("V0301", file, ty.span, "a field cannot hold a `ref`", "references are temporary")
                            .help("store the value itself, or a `ptr[T]` in unsafe code");
                    }
                    fields.push(FieldDef {
                        name: name.name.clone(),
                        ty: fty,
                        default: None,
                        public: member.vis == Vis::Public,
                        private: member.vis == Vis::Private,
                        span: name.span,
                    });
                }
                MemberKind::Property { name, ty, .. } => {
                    let pty = self.resolve_type(ty, &scope);
                    if let Some(p) = self.p.adts[id.0 as usize].properties.iter_mut().find(|p| p.name == name.name) {
                        p.ty = pty;
                    }
                }
                _ => {}
            }
        }
        self.p.adts[id.0 as usize].fields = fields;
        // Methods.
        for member in &t.members {
            match &member.kind {
                MemberKind::Method(f) => {
                    if let Some(fid) = self.p.adts[id.0 as usize].methods.get(&f.name.name).copied() {
                        self.func_signature(fid, f, &scope, Some(self_ty));
                    }
                }
                MemberKind::Init(f) => {
                    if let Some(fid) = self.p.adts[id.0 as usize].init {
                        self.func_signature(fid, f, &scope, Some(self_ty));
                        let def = &mut self.p.funcs[fid.0 as usize];
                        def.receiver = None;
                        if f.ret.is_some() {
                            self.error("V0204", file, f.span, "`init` cannot declare a return type", "it returns the new value");
                        }
                        let def = &mut self.p.funcs[fid.0 as usize];
                        def.ret = self_ty;
                    }
                }
                MemberKind::Deinit(_) => {
                    if let Some(fid) = self.p.adts[id.0 as usize].deinit {
                        let def = &mut self.p.funcs[fid.0 as usize];
                        def.self_ty = Some(self_ty);
                        def.receiver = Some(ParamMode::Mut);
                    }
                }
                MemberKind::Property { name, ty, .. } => {
                    let pty = self.resolve_type(ty, &scope);
                    let prop = self.p.adts[id.0 as usize].properties.iter().find(|p| p.name == name.name).cloned();
                    if let Some(prop) = prop {
                        if let Some(g) = prop.getter {
                            let def = &mut self.p.funcs[g.0 as usize];
                            def.self_ty = Some(self_ty);
                            def.receiver = Some(ParamMode::Borrow);
                            def.ret = pty;
                        }
                        if let Some(s) = prop.setter {
                            let def = &mut self.p.funcs[s.0 as usize];
                            def.self_ty = Some(self_ty);
                            def.receiver = Some(ParamMode::Mut);
                            if let MemberKind::Property { set: Some((pname, _)), .. } = &member.kind {
                                def.params = vec![ParamDef { name: pname.name.clone(), ty: pty, mode: ParamMode::Own, span: pname.span }];
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if layout::has_infinite_size(self.p, id) {
            self.error("V0205", file, t.name.span, format!("type `{}` contains itself and would have infinite size", t.name.name), "recursive type")
                .help("store the recursive part behind a pointer, e.g. in a `List[T]` or `Box[T]`");
        }
    }

    fn enum_signature(&mut self, id: AdtId, e: &ast::EnumDecl, base: &TypeScope) {
        let generics = self.p.adts[id.0 as usize].generics.clone();
        let mut scope = base.clone();
        self.bind_generics(&generics, &e.generics, &mut scope);
        let args = generics.iter().map(|g| GArg::Ty(self.p.types.intern(TyKind::Param(*g)))).collect();
        let self_ty = self.p.types.intern(TyKind::Adt(id, args));
        scope.self_ty = Some(self_ty);
        let file = scope.file;
        let repr = match &e.repr {
            Some(r) => {
                let t = self.resolve_type(r, &scope);
                if self.p.types.as_int(t).is_none() {
                    self.error("V0206", file, r.span, "an enum representation must be an integer type", "not an integer type");
                    I32
                } else {
                    t
                }
            }
            None => I32,
        };
        let has_payload = e.variants.iter().any(|v| !v.fields.is_empty());
        if has_payload && e.repr.is_some() {
            self.error("V0206", file, e.name.span, "an enum with payloads cannot choose an integer representation", "tagged union");
        }
        let mut variants: Vec<VariantDef> = Vec::new();
        let mut next: i128 = 0;
        for v in &e.variants {
            if variants.iter().any(|x| x.name == v.name.name) {
                self.error("V0504", file, v.name.span, format!("variant `{}` is declared twice", v.name.name), "duplicate variant");
            }
            let value = match &v.value {
                Some(expr) => self.const_int(expr, &scope).unwrap_or(next),
                None => next,
            };
            if variants.iter().any(|x| x.value == value) && v.value.is_some() {
                self.error("V0206", file, v.name.span, format!("variant value {value} is used twice"), "duplicate value");
            }
            if let Some(ri) = self.p.types.as_int(repr) {
                if value < ri.min() || value > ri.max() {
                    self.error("V0206", file, v.name.span, format!("variant value {value} does not fit in `{}`", ri.name()), "out of range");
                }
            }
            next = value + 1;
            let fields = v.fields.iter().map(|(n, t)| (n.as_ref().map(|n| n.name.clone()), self.resolve_type(t, &scope))).collect();
            variants.push(VariantDef { name: v.name.name.clone(), fields, value, span: v.span });
        }
        let def = &mut self.p.adts[id.0 as usize];
        def.kind = AdtKind::Enum { repr, has_payload };
        def.variants = variants;
        for member in &e.members {
            if let MemberKind::Method(f) = &member.kind {
                if let Some(fid) = self.p.adts[id.0 as usize].methods.get(&f.name.name).copied() {
                    self.func_signature(fid, f, &scope, Some(self_ty));
                }
            }
        }
        if layout::has_infinite_size(self.p, id) {
            self.error("V0205", file, e.name.span, format!("enum `{}` contains itself and would have infinite size", e.name.name), "recursive type");
        }
    }

    pub fn tactics(&mut self, tactics: &[ast::Tactic], file: FileId, site: TacticSite) -> Vec<TacticKind> {
        let mut out = Vec::new();
        for t in tactics {
            let kind = match t.name.name.as_str() {
                "inline" => TacticKind::Inline,
                "noinline" => TacticKind::NoInline,
                "hot" => TacticKind::Hot,
                "cold" => TacticKind::Cold,
                "simd" => TacticKind::Simd,
                "parallel" => TacticKind::Parallel,
                "reduce" => TacticKind::Reduce,
                "fuse" => TacticKind::Fuse,
                "unroll" => {
                    let n = match &t.arg {
                        Some(e) => match &e.kind {
                            ast::ExprKind::Int(v) if (1..=64).contains(v) => *v as u32,
                            _ => {
                                self.error("V0601", file, t.span, "`unroll` takes a factor between 1 and 64", "invalid factor");
                                continue;
                            }
                        },
                        None => 4,
                    };
                    TacticKind::Unroll(n)
                }
                other => {
                    let known = ["inline", "noinline", "hot", "cold", "simd", "parallel", "reduce", "unroll", "fuse"];
                    let d = self.error("V0602", file, t.name.span, format!("unknown tactic `{other}`"), "not a tactic");
                    match suggest(other, known.iter().copied()) {
                        Some(s) => d.help.push(format!("did you mean `{s}`?")),
                        None => d.help.push("available tactics: inline, noinline, hot, cold, simd, parallel, reduce, unroll(n), fuse".into()),
                    }
                    continue;
                }
            };
            if t.arg.is_some() && !matches!(kind, TacticKind::Unroll(_)) {
                self.error("V0601", file, t.span, format!("tactic `{}` takes no argument", t.name.name), "unexpected argument");
            }
            let allowed = match site {
                TacticSite::Function => matches!(kind, TacticKind::Inline | TacticKind::NoInline | TacticKind::Hot | TacticKind::Cold),
                TacticSite::Region => matches!(
                    kind,
                    TacticKind::Simd
                        | TacticKind::Parallel
                        | TacticKind::Reduce
                        | TacticKind::Unroll(_)
                        | TacticKind::Hot
                        | TacticKind::Cold
                        | TacticKind::Fuse
                ),
                TacticSite::Loop => matches!(kind, TacticKind::Simd | TacticKind::Unroll(_) | TacticKind::Parallel),
            };
            if !allowed {
                let site_name = match site {
                    TacticSite::Function => "a function",
                    TacticSite::Region => "a region",
                    TacticSite::Loop => "a loop",
                };
                let help = match site {
                    TacticSite::Function => "functions accept inline, noinline, hot and cold",
                    TacticSite::Region => "regions accept simd, parallel, reduce, unroll(n), hot, cold and fuse",
                    TacticSite::Loop => "loops accept simd, unroll(n) and parallel",
                };
                self.error("V0603", file, t.span, format!("tactic `{}` does not apply to {site_name}", t.name.name), "not applicable").help(help);
                continue;
            }
            if out.contains(&kind) {
                self.error("V0604", file, t.span, format!("tactic `{}` is repeated", t.name.name), "duplicate");
                continue;
            }
            out.push(kind);
        }
        if out.contains(&TacticKind::Inline) && out.contains(&TacticKind::NoInline) {
            if let Some(t) = tactics.first() {
                self.error("V0604", file, t.span, "`inline` and `noinline` contradict each other", "conflicting tactics");
            }
        }
        if out.contains(&TacticKind::Hot) && out.contains(&TacticKind::Cold) {
            if let Some(t) = tactics.first() {
                self.error("V0604", file, t.span, "`hot` and `cold` contradict each other", "conflicting tactics");
            }
        }
        out
    }

    // ----- bounds and impls -----------------------------------------------

    pub fn check_type_bounds(&mut self, ty: TyId, file: FileId, span: Span) {
        let TyKind::Adt(a, args) = self.p.types.kind(ty).clone() else { return };
        let generics = self.p.adts[a.0 as usize].generics.clone();
        for (p, arg) in generics.iter().zip(&args) {
            if let GArg::Ty(t) = arg {
                let bounds = self.p.params[p.0 as usize].bounds.clone();
                for b in bounds {
                    if !implements(self.p, *t, b) {
                        let tn = self.p.ty_name(*t);
                        let bn = self.p.ifaces[b.0 as usize].name.clone();
                        let pn = self.p.params[p.0 as usize].name.clone();
                        self.error("V0207", file, span, format!("`{tn}` does not implement `{bn}`"), format!("required by `{pn}: {bn}`"))
                            .help(format!("add `impl {bn} for {tn} [ ... ]`"));
                    }
                }
            }
        }
    }

    fn check_impls(&mut self) {
        for i in 0..self.p.impls.len() {
            let imp = self.p.impls[i].clone();
            if imp.iface.0 == u32::MAX || imp.target == ERROR {
                continue;
            }
            let iface = self.p.ifaces[imp.iface.0 as usize].clone();
            let file = self.p.modules[imp.module.0 as usize].files[0];
            for mid in &iface.methods {
                let name = self.p.funcs[mid.0 as usize].name.clone();
                let has_default = self.iface_method_has_body(*mid);
                match imp.methods.get(&name) {
                    Some(fid) => {
                        let want = self.p.funcs[mid.0 as usize].clone();
                        let have = self.p.funcs[fid.0 as usize].clone();
                        // Compare signatures with Self and interface args substituted.
                        let mut subst: HashMap<ParamId, GArg> = HashMap::new();
                        subst.insert(iface.self_param, GArg::Ty(imp.target));
                        for (p, a) in iface.generics.iter().zip(&imp.iface_args) {
                            subst.insert(*p, *a);
                        }
                        let mut ok = want.params.len() == have.params.len();
                        if ok {
                            for (w, h) in want.params.iter().zip(&have.params) {
                                let wt = self.p.types.subst(w.ty, &subst);
                                if wt != h.ty || (w.mode == ParamMode::Own) != (h.mode == ParamMode::Own) {
                                    ok = false;
                                }
                            }
                        }
                        let wr = self.p.types.subst(want.ret, &subst);
                        let we = want.error.map(|e| self.p.types.subst(e, &subst));
                        if wr != have.ret || we != have.error {
                            ok = false;
                        }
                        let want_mut = want.receiver == Some(ParamMode::Mut);
                        let have_mut = have.receiver == Some(ParamMode::Mut);
                        if have_mut && !want_mut {
                            self.error(
                                "V0208",
                                have.file,
                                have.span,
                                format!("`{name}` mutates `self`, but the interface declares a read-only receiver"),
                                "receiver mismatch",
                            )
                            .help(format!("declare it as `func {name}(mut self, ...)` in interface `{}`", iface.name));
                        }
                        if !ok {
                            self.error(
                                "V0208",
                                have.file,
                                have.span,
                                format!("method `{name}` does not match its declaration in `{}`", iface.name),
                                "signature mismatch",
                            )
                            .also(want.file, want.span, "declared here");
                        }
                    }
                    None if has_default => {}
                    None => {
                        let tn = self.p.ty_name(imp.target);
                        self.error("V0209", file, imp.span, format!("`impl {} for {tn}` is missing method `{name}`", iface.name), "incomplete implementation");
                    }
                }
            }
            for (name, fid) in &imp.methods {
                if !iface.methods.iter().any(|m| self.p.funcs[m.0 as usize].name == *name) {
                    let f = &self.p.funcs[fid.0 as usize];
                    let (ff, fs) = (f.file, f.span);
                    self.error("V0209", ff, fs, format!("`{name}` is not a method of interface `{}`", iface.name), "not in the interface");
                }
            }
            // Overlapping implementations.
            for j in 0..i {
                let other = &self.p.impls[j];
                if other.iface == imp.iface && other.iface_args == imp.iface_args && other.target == imp.target {
                    let tn = self.p.ty_name(imp.target);
                    self.error("V0210", file, imp.span, format!("`{}` is implemented twice for `{tn}`", iface.name), "duplicate implementation");
                }
            }
        }
    }

    fn iface_method_has_body(&self, f: FuncId) -> bool {
        let Some(aref) = self.p.funcs[f.0 as usize].ast else { return false };
        let item = &self.p.modules[aref.module.0 as usize].asts[aref.file_index as usize].items[aref.item as usize];
        match (&item.kind, aref.member) {
            (ItemKind::Interface(i), Some(mi)) => i.methods[mi as usize].body.is_some(),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TacticSite {
    Function,
    Region,
    Loop,
}

pub fn path_text(path: &[ast::Ident]) -> String {
    path.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(".")
}

/// Converts an expression in a type position into a type expression.
pub fn expr_to_type_expr(e: &ast::Expr) -> Option<ast::TypeExpr> {
    use ast::ExprKind as E;
    let span = e.span;
    match &e.kind {
        E::TypeExpr(t) => Some(t.clone()),
        E::Ident(name) if name == "Self" => Some(ast::TypeExpr { kind: TypeExprKind::SelfType, span }),
        E::Ident(name) => Some(ast::TypeExpr { kind: TypeExprKind::Path { path: vec![ast::Ident { name: name.clone(), span }], args: None }, span }),
        E::Field(..) => {
            let mut path = Vec::new();
            collect_path(e, &mut path)?;
            Some(ast::TypeExpr { kind: TypeExprKind::Path { path, args: None }, span })
        }
        E::Index(base, args) => {
            let mut path = Vec::new();
            if collect_path(base, &mut path).is_some() {
                let args = args
                    .iter()
                    .map(|a| match expr_to_type_expr(a) {
                        Some(t) if !matches!(a.kind, E::Int(_) | E::Binary(..)) => TypeArg::Type(t),
                        _ => TypeArg::Expr(a.clone()),
                    })
                    .collect();
                Some(ast::TypeExpr { kind: TypeExprKind::Path { path, args: Some(args) }, span })
            } else {
                let elem = expr_to_type_expr(base)?;
                if args.len() != 1 {
                    return None;
                }
                Some(ast::TypeExpr { kind: TypeExprKind::Array { elem: Box::new(elem), len: Box::new(args[0].clone()) }, span })
            }
        }
        E::OptionalType(inner) => Some(ast::TypeExpr { kind: TypeExprKind::Optional(Box::new(expr_to_type_expr(inner)?)), span }),
        _ => None,
    }
}

fn collect_path(e: &ast::Expr, out: &mut Vec<ast::Ident>) -> Option<()> {
    match &e.kind {
        ast::ExprKind::Ident(n) => {
            out.push(ast::Ident { name: n.clone(), span: e.span });
            Some(())
        }
        ast::ExprKind::Field(base, name) => {
            collect_path(base, out)?;
            out.push(name.clone());
            Some(())
        }
        _ => None,
    }
}

fn type_expr_to_expr(t: &ast::TypeExpr) -> Option<ast::Expr> {
    match &t.kind {
        TypeExprKind::Path { path, args: None } if path.len() == 1 => Some(ast::Expr { kind: ast::ExprKind::Ident(path[0].name.clone()), span: t.span }),
        _ => None,
    }
}

/// Names whose values a body mutates through `claim mut` or `each ref`.
pub fn scan_mut_roots(body: &ast::Body) -> HashSet<String> {
    let mut out = HashSet::new();
    match body {
        ast::Body::Block(b) => scan_block(b, &mut out),
        ast::Body::Expr(e) => scan_expr(e, &mut out),
    }
    out
}

fn root_name(e: &ast::Expr) -> Option<String> {
    match &e.kind {
        ast::ExprKind::Ident(n) => Some(n.clone()),
        ast::ExprKind::SelfValue => Some("self".into()),
        ast::ExprKind::Field(b, _) | ast::ExprKind::Index(b, _) => root_name(b),
        _ => None,
    }
}

fn scan_block(b: &ast::Block, out: &mut HashSet<String>) {
    for s in &b.stmts {
        scan_stmt(s, out);
    }
}

fn scan_stmt(s: &ast::Stmt, out: &mut HashSet<String>) {
    use ast::StmtKind as S;
    match &s.kind {
        S::Claim { mutable, targets, body } => {
            if *mutable {
                for t in targets {
                    if let Some(n) = root_name(t) {
                        out.insert(n);
                    }
                }
            }
            scan_block(body, out);
        }
        S::Each { binding, iter, body, .. } => {
            if binding.by_ref {
                if let Some(n) = root_name(iter) {
                    out.insert(n);
                }
            }
            scan_expr(iter, out);
            scan_block(body, out);
        }
        S::When { cond, then, otherwise } => {
            scan_expr(cond, out);
            scan_block(then, out);
            match otherwise {
                Some(ast::ElseBranch::Block(b)) => scan_block(b, out),
                Some(ast::ElseBranch::When(s)) => scan_stmt(s, out),
                None => {}
            }
        }
        S::While { cond, body, .. } => {
            scan_expr(cond, out);
            scan_block(body, out);
        }
        S::Region { body, .. } | S::Unsafe(body) | S::Block(body) | S::Compile(body) => scan_block(body, out),
        S::CompileWhen { then, otherwise, .. } => {
            scan_block(then, out);
            if let Some(o) = otherwise {
                scan_block(o, out);
            }
        }
        S::Defer(inner) => scan_stmt(inner, out),
        S::Expr(e) | S::Return(Some(e)) | S::Yield(e) | S::Fail(e) => scan_expr(e, out),
        S::Assign { value, target, .. } => {
            scan_expr(value, out);
            scan_expr(target, out);
        }
        S::Decl { value: Some(v), .. } | S::Const { value: v, .. } | S::Task { value: v, .. } => scan_expr(v, out),
        _ => {}
    }
}

fn scan_expr(e: &ast::Expr, out: &mut HashSet<String>) {
    if let ast::ExprKind::Match(s, arms) = &e.kind {
        scan_expr(s, out);
        for arm in arms {
            if let ast::ArmBody::Block(b) = &arm.body {
                scan_block(b, out);
            }
        }
    }
}

/// Whether `ty` satisfies interface `iface`.
pub fn implements(p: &Program, ty: TyId, iface: IfaceId) -> bool {
    let lang = p.lang;
    let k = p.types.kind(ty).clone();
    if let TyKind::Param(param) = k {
        let def = &p.params[param.0 as usize];
        return def.bounds.contains(&iface) || (Some(iface) == lang.copy && p.param_is_copy(param));
    }
    if ty == ERROR {
        return true;
    }
    let is_int = matches!(k, TyKind::Int(_));
    let is_float = matches!(k, TyKind::Float(_));
    let plain_enum = matches!(&k, TyKind::Adt(a, _) if matches!(p.adts[a.0 as usize].kind, AdtKind::Enum { has_payload: false, .. }));
    if Some(iface) == lang.numeric {
        return is_int || is_float;
    }
    if Some(iface) == lang.integer {
        return is_int;
    }
    if Some(iface) == lang.float {
        return is_float;
    }
    if Some(iface) == lang.ord {
        return is_int || is_float || matches!(k, TyKind::Char | TyKind::Str);
    }
    if Some(iface) == lang.eq {
        return is_int || is_float || plain_enum || matches!(k, TyKind::Char | TyKind::Str | TyKind::Bool | TyKind::Ptr(_));
    }
    if Some(iface) == lang.copy {
        return !p.needs_drop(ty);
    }
    if let TyKind::Dyn(i) = k {
        if i == iface {
            return true;
        }
    }
    find_impl(p, iface, ty).is_some()
}

/// Finds the implementation of `iface` for `ty`, with the substitution for the impl's generics.
pub fn find_impl(p: &Program, iface: IfaceId, ty: TyId) -> Option<(ImplId, HashMap<ParamId, GArg>)> {
    for (i, imp) in p.impls.iter().enumerate() {
        if imp.iface != iface {
            continue;
        }
        let mut subst = HashMap::new();
        if match_type(&p.types, imp.target, ty, &imp.generics, &mut subst) {
            return Some((ImplId(i as u32), subst));
        }
    }
    None
}

/// Structural matching of `pattern` (which may mention `vars`) against `ty`.
pub fn match_type(types: &Types, pattern: TyId, ty: TyId, vars: &[ParamId], subst: &mut HashMap<ParamId, GArg>) -> bool {
    if pattern == ty {
        return true;
    }
    match (types.kind(pattern), types.kind(ty)) {
        (TyKind::Param(p), _) if vars.contains(p) => match subst.get(p) {
            Some(GArg::Ty(t)) => *t == ty,
            Some(_) => false,
            None => {
                subst.insert(*p, GArg::Ty(ty));
                true
            }
        },
        (TyKind::Array(a, la), TyKind::Array(b, lb)) => {
            let len_ok = match (la, lb) {
                (Len::Known(x), Len::Known(y)) => x == y,
                (Len::Param(p), Len::Known(y)) if vars.contains(p) => match subst.get(p) {
                    Some(GArg::Const(c)) => *c == *y as i128,
                    None => {
                        subst.insert(*p, GArg::Const(*y as i128));
                        true
                    }
                    _ => false,
                },
                (x, y) => x == y,
            };
            len_ok && match_type(types, *a, *b, vars, subst)
        }
        (TyKind::Span(a), TyKind::Span(b))
        | (TyKind::Ptr(a), TyKind::Ptr(b))
        | (TyKind::Ref(a), TyKind::Ref(b))
        | (TyKind::Optional(a), TyKind::Optional(b))
        | (TyKind::Task(a), TyKind::Task(b)) => match_type(types, *a, *b, vars, subst),
        (TyKind::Result(a1, e1), TyKind::Result(a2, e2)) => match_type(types, *a1, *a2, vars, subst) && match_type(types, *e1, *e2, vars, subst),
        (TyKind::Adt(a, xs), TyKind::Adt(b, ys)) if a == b && xs.len() == ys.len() => {
            let (xs, ys) = (xs.clone(), ys.clone());
            xs.iter().zip(&ys).all(|(x, y)| match (x, y) {
                (GArg::Ty(x), GArg::Ty(y)) => match_type(types, *x, *y, vars, subst),
                (GArg::ConstParam(p), GArg::Const(c)) if vars.contains(p) => match subst.get(p) {
                    Some(GArg::Const(d)) => d == c,
                    None => {
                        subst.insert(*p, GArg::Const(*c));
                        true
                    }
                    _ => false,
                },
                (x, y) => x == y,
            })
        }
        (TyKind::Func(ps, r), TyKind::Func(qs, s)) if ps.len() == qs.len() => {
            let (ps, qs, r, s) = (ps.clone(), qs.clone(), *r, *s);
            ps.iter().zip(&qs).all(|(a, b)| match_type(types, *a, *b, vars, subst)) && match_type(types, r, s, vars, subst)
        }
        _ => false,
    }
}
