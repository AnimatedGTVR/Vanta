//! C11 code generation.
//!
//! Vanta compiles to C and then to native code with a system C compiler
//! (GCC or Clang). This module turns a checked [`Program`] into one C
//! translation unit: monomorphized functions, concrete type definitions in
//! dependency order, drop glue, vtables and the program entry point.
//!
//! The generated C relies on GNU extensions that both GCC and Clang support
//! (statement expressions and overflow builtins). MSVC's `cl` is not a
//! supported backend compiler in 0.2; on Windows, Clang or MinGW-w64 GCC is used.

mod func;

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;

use crate::sema::Program;
use crate::sema::layout::field_order;
use crate::sema::tir::*;
use crate::sema::types::*;
use crate::syntax::ast::ParamMode;

#[derive(Clone, Debug)]
pub struct CgOptions {
    pub debug: bool,
    pub contracts: bool,
    /// Emit `#line` directives that point back into `.va` sources.
    pub line_directives: bool,
    /// Generate the test-runner entry point instead of `main`.
    pub test: bool,
    pub freestanding: bool,
    /// Build a library: no entry point; `export` functions are the interface.
    pub library: bool,
    /// Plain C for small compilers (the playground's wcc): no asm labels.
    /// Defines VT_PORTABLE for the runtime header.
    pub portable: bool,
}

/// Functions the runtime header declares itself; a portable build refers to
/// them by name instead of declaring them again with Vanta's types.
const HEADER_FUNCTIONS: &[&str] = &[
    "vt_panic_cstr",
    "vt_panic_str",
    "vt_panic_unreachable",
    "vt_panic_overflow",
    "vt_panic_bounds",
    "vt_assert_fail",
    "vt_contract_fail",
    "vt_rt_init",
    "vt_main_failed",
    "vt_test_main",
    "vt_task_spawn",
    "vt_task_join",
    "vt_task_result",
    "vt_task_free",
    "vt_parallel_workers",
    "vt_parallel_for",
    "vt_utf8_valid",
];

pub struct Output {
    pub c_source: String,
    /// Test names, in the order the test runner numbers them.
    pub tests: Vec<String>,
    /// Libraries to link (from `extern` declarations and manifests).
    pub link_libs: Vec<String>,
}

pub fn generate(p: &mut Program, opts: &CgOptions) -> Output {
    HEX_FLOATS.with(|h| h.set(opts.portable));
    let mut g = Gen::new(p, opts.clone());
    g.run();
    let out = g.finish();
    HEX_FLOATS.with(|h| h.set(false));
    out
}

thread_local! {
    /// Write float literals in hexadecimal (`0x1.8p+3`): exact even when the C
    /// compiler's decimal parsing rounds differently (wcc in the browser).
    static HEX_FLOATS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) type Subst = HashMap<ParamId, GArg>;

pub(crate) struct Gen<'p> {
    pub p: &'p mut Program,
    pub opts: CgOptions,
    pub types_out: String,
    pub protos_out: String,
    pub funcs_out: String,
    pub globals_out: String,
    pub ty_names: HashMap<TyId, String>,
    pub ty_defined: HashSet<TyId>,
    pub ty_defining: HashSet<TyId>,
    /// Types declared ahead but not yet defined (see `cty_ref`).
    pub ty_pending: Vec<TyId>,
    pub instances: HashMap<(FuncId, Vec<GArg>), String>,
    pub queue: VecDeque<(FuncId, Vec<GArg>, String)>,
    pub drop_fns: HashMap<TyId, String>,
    pub vtables: HashMap<(IfaceId, TyId), String>,
    pub dyn_wrappers: HashMap<(FuncId, Vec<GArg>), String>,
    pub thunks: HashMap<(FuncId, Vec<GArg>), (String, String)>,
    pub counter: u32,
    pub tests: Vec<(String, String)>,
    pub globals_done: HashSet<GlobalId>,
    pub global_inits: String,
}

/// How a parameter is passed in C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    Value,
    /// A pointer to the caller's value (read-only borrows of aggregates, and `mut`).
    Ptr,
}

pub(crate) fn sanitize(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect()
}

/// A C string literal for raw bytes.
pub(crate) fn c_string(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 2);
    out.push('"');
    let mut prev_hex = false;
    for &b in bytes {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            b'?' => out.push_str("\\?"),
            0x20..=0x7e => {
                // A hex escape followed by a hex digit would be read as part of the escape.
                if prev_hex && (b as char).is_ascii_hexdigit() {
                    out.push_str("\"\"");
                }
                out.push(b as char);
            }
            _ => {
                let _ = write!(out, "\\x{b:02x}");
                prev_hex = true;
                continue;
            }
        }
        prev_hex = false;
    }
    out.push('"');
    out
}

impl<'p> Gen<'p> {
    fn new(p: &'p mut Program, opts: CgOptions) -> Self {
        Gen {
            p,
            opts,
            types_out: String::new(),
            protos_out: String::new(),
            funcs_out: String::new(),
            globals_out: String::new(),
            ty_names: HashMap::new(),
            ty_defined: HashSet::new(),
            ty_defining: HashSet::new(),
            ty_pending: Vec::new(),
            instances: HashMap::new(),
            queue: VecDeque::new(),
            drop_fns: HashMap::new(),
            vtables: HashMap::new(),
            dyn_wrappers: HashMap::new(),
            thunks: HashMap::new(),
            counter: 0,
            tests: Vec::new(),
            globals_done: HashSet::new(),
            global_inits: String::new(),
        }
    }

    pub fn fresh(&mut self, prefix: &str) -> String {
        self.counter += 1;
        format!("{prefix}{}", self.counter)
    }

    fn run(&mut self) {
        // Roots: main, exported functions, tests.
        if let Some(entry) = self.p.entry {
            if !self.opts.test && !self.opts.library {
                self.instance(entry, Vec::new());
            }
        }
        for i in 0..self.p.funcs.len() {
            let f = &self.p.funcs[i];
            if f.is_export && f.generics.is_empty() && f.body.is_some() {
                self.instance(FuncId(i as u32), Vec::new());
            }
        }
        if self.opts.test {
            let tests = self.p.tests.clone();
            for t in tests {
                let name = self.instance(t, Vec::new());
                let label = self.p.funcs[t.0 as usize].test_name.clone().unwrap_or_default();
                self.tests.push((label, name));
            }
        }
        while let Some((f, gargs, name)) = self.queue.pop_front() {
            self.emit_function(f, &gargs, &name);
        }
    }

    fn finish(self) -> Output {
        let mut out = String::new();
        out.push_str("/* Generated by the Vanta compiler ");
        out.push_str(env!("CARGO_PKG_VERSION"));
        out.push_str(". Do not edit. */\n");
        if self.opts.portable {
            out.push_str("#define VT_PORTABLE 1\n");
        }
        out.push_str("#include \"vanta_rt.h\"\n\n");
        out.push_str("/* ---- types ---- */\n");
        out.push_str(&self.types_out);
        out.push_str("\n/* ---- declarations ---- */\n");
        out.push_str(&self.protos_out);
        out.push_str("\n/* ---- globals ---- */\n");
        out.push_str(&self.globals_out);
        out.push_str("\n/* ---- functions ---- */\n");
        out.push_str(&self.funcs_out);
        out.push_str("\nstatic void vt_init_globals(void) {\n");
        out.push_str(&self.global_inits);
        out.push_str("}\n");
        if self.opts.test {
            out.push_str("\nstatic const vt_test_case vt_tests[] = {\n");
            for (label, name) in &self.tests {
                let _ = writeln!(out, "    {{ {}, {name} }},", c_string(label.as_bytes()));
            }
            if self.tests.is_empty() {
                out.push_str("    { 0, 0 },\n");
            }
            out.push_str("};\n");
            let _ = writeln!(
                out,
                "int main(int argc, char **argv) {{ vt_rt_init(argc, argv); vt_init_globals(); return vt_test_main(vt_tests, {}, argc, argv); }}",
                self.tests.len()
            );
        } else if !self.opts.library && !self.opts.freestanding {
            if let Some(entry) = self.p.entry {
                let name = self.instances.get(&(entry, Vec::new())).cloned().unwrap_or_default();
                let def = &self.p.funcs[entry.0 as usize];
                let returns_int = matches!(self.p.types.kind(def.ret), TyKind::Int(_));
                let call = if def.error.is_some() {
                    // `main() -> T ! E`: an error result ends the program with status 1.
                    let ok = if returns_int { "(int)r.u.ok" } else { "0" };
                    format!("__auto_type r = {name}(); if (r.is_err) return vt_main_failed(); return {ok};")
                } else if returns_int {
                    format!("return (int){name}();")
                } else {
                    format!("{name}(); return 0;")
                };
                let _ = writeln!(out, "int main(int argc, char **argv) {{ vt_rt_init(argc, argv); vt_init_globals(); {call} }}");
            }
        } else if self.opts.freestanding && !self.opts.library {
            if let Some(entry) = self.p.entry {
                let name = self.instances.get(&(entry, Vec::new())).cloned().unwrap_or_default();
                let _ =
                    writeln!(out, "/* Freestanding entry: the platform start code calls vt_start. */\nvoid vt_start(void) {{ vt_init_globals(); {name}(); }}");
            }
        } else {
            out.push_str("\n/* Libraries initialize their globals on first use of vt_library_init. */\nvoid vt_library_init(void) { vt_init_globals(); }\n");
        }
        Output { c_source: out, tests: self.tests.into_iter().map(|t| t.0).collect(), link_libs: self.p.link_libs.clone() }
    }

    // ----- instances -----------------------------------------------------

    /// The C name of a function instance, queuing it for emission.
    pub fn instance(&mut self, f: FuncId, gargs: Vec<GArg>) -> String {
        if let Some(n) = self.instances.get(&(f, gargs.clone())) {
            return n.clone();
        }
        let def = &self.p.funcs[f.0 as usize];
        let name = if def.is_extern && gargs.is_empty() {
            // A private C name bound to the foreign symbol with an asm label, so a
            // declaration never conflicts with the prototype in a C header.
            format!("vt_x{}_{}", f.0, sanitize(def.symbol.as_deref().unwrap_or(&def.name)))
        } else if def.is_export && gargs.is_empty() {
            def.symbol.clone().unwrap_or_else(|| def.name.clone())
        } else {
            let base = sanitize(&def.path.replace('.', "_"));
            self.counter += 1;
            format!("vt_{base}_{}", self.counter)
        };
        self.instances.insert((f, gargs.clone()), name.clone());
        let def = self.p.funcs[f.0 as usize].clone();
        if def.is_extern {
            // Declare the C prototype.
            let subst = self.subst_for(f, &gargs);
            let proto = self.prototype(&def, &name, &subst, true);
            let symbol = def.symbol.clone().unwrap_or_else(|| def.name.clone());
            if self.opts.portable {
                // Declare the C function under its own name, and use the private name as an alias.
                if !HEADER_FUNCTIONS.contains(&symbol.as_str()) {
                    let real = self.prototype(&def, &symbol, &subst, true);
                    let _ = writeln!(self.protos_out, "{real};");
                }
                let _ = writeln!(self.protos_out, "#define {name} {symbol}");
            } else {
                let _ = writeln!(self.protos_out, "{proto} __asm__({});", c_string(symbol.as_bytes()));
            }
        } else {
            let subst = self.subst_for(f, &gargs);
            let proto = self.prototype(&def, &name, &subst, false);
            let _ = writeln!(self.protos_out, "{proto};");
            self.queue.push_back((f, gargs, name.clone()));
        }
        name
    }

    pub fn subst_for(&self, f: FuncId, gargs: &[GArg]) -> Subst {
        let params = self.generics_of(f);
        params.into_iter().zip(gargs.iter().copied()).collect()
    }

    /// Generic parameters of a function instance key. Interface default
    /// methods are keyed by `Self` and the interface's parameters.
    pub fn generics_of(&self, f: FuncId) -> Vec<ParamId> {
        let def = &self.p.funcs[f.0 as usize];
        if def.kind == FuncKind::InterfaceMethod {
            if let Some(i) = def.iface {
                let iface = &self.p.ifaces[i.0 as usize];
                let mut v = vec![iface.self_param];
                v.extend(iface.generics.iter().copied());
                v.extend(def.generics.iter().copied());
                return v;
            }
        }
        self.p.func_generics(f)
    }

    pub fn pass_of(&self, mode: ParamMode, ty: TyId) -> Pass {
        match mode {
            ParamMode::Mut => Pass::Ptr,
            ParamMode::Own => Pass::Value,
            ParamMode::Borrow => {
                if self.is_aggregate(ty) {
                    Pass::Ptr
                } else {
                    Pass::Value
                }
            }
        }
    }

    /// Types passed by pointer when borrowed.
    pub fn is_aggregate(&self, ty: TyId) -> bool {
        match self.p.types.kind(ty) {
            TyKind::Adt(a, _) => match &self.p.adts[a.0 as usize].kind {
                AdtKind::Distinct(inner) => self.is_aggregate(*inner),
                AdtKind::Enum { has_payload, .. } => *has_payload,
                AdtKind::Struct => true,
            },
            TyKind::Array(..) | TyKind::Optional(_) | TyKind::Result(..) => true,
            _ => false,
        }
    }

    fn prototype(&mut self, def: &FuncDef, name: &str, subst: &Subst, external: bool) -> String {
        let ret = self.ret_ctype(def, subst);
        let mut params = Vec::new();
        if let (Some(mode), Some(self_ty)) = (def.receiver, def.self_ty) {
            let st = self.p.types.subst(self_ty, subst);
            let ct = self.cty(st);
            params.push(match self.pass_of(mode, st) {
                Pass::Ptr => format!("{ct} *self"),
                Pass::Value => format!("{ct} self"),
            });
        }
        for (i, prm) in def.params.iter().enumerate() {
            let t = self.p.types.subst(prm.ty, subst);
            let ct = self.cty(t);
            let pname = format!("p{i}_{}", sanitize(&prm.name));
            params.push(match self.pass_of(prm.mode, t) {
                Pass::Ptr if !external => format!("{ct} *{pname}"),
                _ => format!("{ct} {pname}"),
            });
        }
        if params.is_empty() {
            params.push("void".into());
        }
        let mut attrs = String::new();
        if !external {
            if !def.is_export {
                attrs.push_str("static ");
            }
            for t in &def.tactics {
                match t {
                    TacticKind::Inline => attrs.push_str("inline __attribute__((always_inline)) "),
                    TacticKind::NoInline => attrs.push_str("__attribute__((noinline)) "),
                    TacticKind::Hot => attrs.push_str("__attribute__((hot)) "),
                    TacticKind::Cold => attrs.push_str("__attribute__((cold)) "),
                    _ => {}
                }
            }
            if def.ret == NEVER {
                attrs.push_str("VT_NORETURN ");
            }
        }
        format!("{attrs}{ret} {name}({})", params.join(", "))
    }

    pub fn ret_ctype(&mut self, def: &FuncDef, subst: &Subst) -> String {
        let ret = self.p.types.subst(def.ret, subst);
        match def.error {
            Some(e) => {
                let e = self.p.types.subst(e, subst);
                let r = self.p.types.intern(TyKind::Result(ret, e));
                self.cty(r)
            }
            None => {
                if ret == VOID || ret == NEVER {
                    "void".into()
                } else {
                    self.cty(ret)
                }
            }
        }
    }

    // ----- types ---------------------------------------------------------

    /// The C type for a concrete Vanta type, defining it if needed.
    pub fn cty(&mut self, ty: TyId) -> String {
        if let Some(n) = self.ty_names.get(&ty) {
            if self.ty_defined.contains(&ty) || self.ty_defining.contains(&ty) {
                return n.clone();
            }
        }
        let kind = self.p.types.kind(ty).clone();
        let simple = match &kind {
            TyKind::Void | TyKind::Never => Some("vt_unit".to_string()),
            TyKind::Bool => Some("bool".into()),
            TyKind::Char => Some("uint32_t".into()),
            TyKind::Int(i) => Some(int_ctype(*i).into()),
            TyKind::IntLit => Some("int64_t".into()),
            TyKind::Float(FloatTy::F32) => Some("float".into()),
            TyKind::Float(FloatTy::F64) | TyKind::FloatLit => Some("double".into()),
            TyKind::Str => Some("vt_str".into()),
            TyKind::Ptr(e) | TyKind::Ref(e) => {
                let inner = self.cty_ref(*e);
                Some(format!("{inner}*"))
            }
            TyKind::Task(_) => Some("vt_task*".into()),
            TyKind::Error | TyKind::NoneLit | TyKind::NullLit | TyKind::Param(_) => Some("void*".into()),
            _ => None,
        };
        if let Some(s) = simple {
            self.ty_names.insert(ty, s.clone());
            self.ty_defined.insert(ty);
            return s;
        }
        if let TyKind::Adt(a, _) = &kind {
            let def = &self.p.adts[a.0 as usize];
            match def.kind.clone() {
                AdtKind::Distinct(inner) => {
                    let (_, subst) = self.p.adt_subst(ty).unwrap();
                    let inner = self.p.types.subst(inner, &subst);
                    let s = self.cty(inner);
                    self.ty_names.insert(ty, s.clone());
                    self.ty_defined.insert(ty);
                    return s;
                }
                AdtKind::Enum { repr, has_payload: false } => {
                    let s = self.cty(repr);
                    self.ty_names.insert(ty, s.clone());
                    self.ty_defined.insert(ty);
                    return s;
                }
                _ => {}
            }
        }
        if let TyKind::Func(ps, r) = &kind {
            let name = format!("vt_fn{}", ty.0);
            self.ty_names.insert(ty, name.clone());
            self.ty_defining.insert(ty);
            let rc = if *r == VOID || *r == NEVER { "void".to_string() } else { self.cty(*r) };
            let pcs: Vec<String> = ps.iter().map(|p| self.cty(*p)).collect();
            let _ = writeln!(self.types_out, "typedef {rc} (*{name})({});", if pcs.is_empty() { "void".into() } else { pcs.join(", ") });
            self.ty_defining.remove(&ty);
            self.ty_defined.insert(ty);
            return name;
        }
        let name = self.aggregate_name(ty, &kind);
        self.ty_names.insert(ty, name.clone());
        if self.ty_defining.contains(&ty) {
            return name;
        }
        self.ty_defining.insert(ty);
        let _ = writeln!(self.types_out, "typedef struct {name} {name};");
        let body = self.aggregate_body(ty, &kind);
        let _ = writeln!(self.types_out, "struct {name} {{\n{body}}};");
        if let Some(l) = crate::sema::layout::layout_of(self.p, ty) {
            if l.size > 0 && !matches!(kind, TyKind::Dyn(_)) {
                let _ = writeln!(self.types_out, "VT_LAYOUT({name}, {}, {});", l.size, l.align);
            }
        }
        self.ty_defining.remove(&ty);
        self.ty_defined.insert(ty);
        self.define_pending();
        name
    }

    /// Defines the types that `cty_ref` put off, once no type is being written.
    fn define_pending(&mut self) {
        while self.ty_defining.is_empty() {
            let Some(ty) = self.ty_pending.pop() else { break };
            let _ = self.cty_after_forward(ty);
        }
    }

    /// The C name of a type used behind a pointer: only a forward declaration is required.
    fn cty_ref(&mut self, ty: TyId) -> String {
        let kind = self.p.types.kind(ty).clone();
        let is_struct = match &kind {
            TyKind::Adt(a, _) => matches!(self.p.adts[a.0 as usize].kind, AdtKind::Struct | AdtKind::Enum { has_payload: true, .. }),
            TyKind::Array(..) | TyKind::Optional(_) | TyKind::Result(..) | TyKind::Span(_) | TyKind::Dyn(_) => true,
            _ => false,
        };
        if is_struct && !self.ty_defined.contains(&ty) {
            if let Some(n) = self.ty_names.get(&ty) {
                return n.clone();
            }
            let name = self.aggregate_name(ty, &kind);
            self.ty_names.insert(ty, name.clone());
            let _ = writeln!(self.types_out, "typedef struct {name} {name};");
            // Give it a full definition too, so code can use it. Not while another type is
            // being written: this one may contain that type (`type Node [ kids: List[Node] ]`),
            // which is not complete yet. Then it waits until that type is finished.
            if self.ty_defining.is_empty() {
                let _ = self.cty_after_forward(ty);
            } else {
                self.ty_pending.push(ty);
            }
            return name;
        }
        self.cty(ty)
    }

    fn cty_after_forward(&mut self, ty: TyId) -> String {
        // The forward typedef is already written; emit the body now unless we are inside its definition.
        if self.ty_defined.contains(&ty) || self.ty_defining.contains(&ty) {
            return self.ty_names[&ty].clone();
        }
        let kind = self.p.types.kind(ty).clone();
        let name = self.ty_names[&ty].clone();
        self.ty_defining.insert(ty);
        let body = self.aggregate_body(ty, &kind);
        let _ = writeln!(self.types_out, "struct {name} {{\n{body}}};");
        self.ty_defining.remove(&ty);
        self.ty_defined.insert(ty);
        self.define_pending();
        name
    }

    fn aggregate_name(&self, ty: TyId, kind: &TyKind) -> String {
        match kind {
            TyKind::Adt(a, _) => format!("vt_{}_{}", sanitize(&self.p.adts[a.0 as usize].name), ty.0),
            TyKind::Array(..) => format!("vt_arr{}", ty.0),
            TyKind::Span(_) => format!("vt_span{}", ty.0),
            TyKind::Optional(_) => format!("vt_opt{}", ty.0),
            TyKind::Result(..) => format!("vt_res{}", ty.0),
            TyKind::Dyn(i) => format!("vt_dyn_{}_{}", sanitize(&self.p.ifaces[i.0 as usize].name), ty.0),
            _ => format!("vt_t{}", ty.0),
        }
    }

    fn aggregate_body(&mut self, ty: TyId, kind: &TyKind) -> String {
        let mut b = String::new();
        match kind {
            TyKind::Array(e, len) => {
                let n = match len {
                    Len::Known(n) => *n,
                    Len::Param(_) => 0,
                };
                let ec = self.cty(*e);
                let _ = writeln!(b, "    {ec} v[{}];", n.max(1));
            }
            TyKind::Span(e) => {
                let ec = self.cty_ref(*e);
                let _ = writeln!(b, "    {ec} *ptr;\n    size_t len;");
            }
            TyKind::Optional(e) => {
                if *e == VOID {
                    b.push_str("    bool some;\n");
                } else {
                    let ec = self.cty(*e);
                    let _ = writeln!(b, "    {ec} value;\n    bool some;");
                }
            }
            TyKind::Result(t, e) => {
                b.push_str("    union {\n");
                if *t != VOID && *t != NEVER {
                    let tc = self.cty(*t);
                    let _ = writeln!(b, "        {tc} ok;");
                } else {
                    b.push_str("        vt_unit ok;\n");
                }
                let ec = self.cty(*e);
                let _ = writeln!(b, "        {ec} err;\n    }} u;\n    bool is_err;");
            }
            TyKind::Dyn(i) => {
                let vt = self.vtable_type(*i);
                let _ = writeln!(b, "    void *data;\n    const {vt} *vt;");
            }
            TyKind::Adt(a, _) => {
                let def = self.p.adts[a.0 as usize].clone();
                let (_, subst) = self.p.adt_subst(ty).unwrap();
                match &def.kind {
                    AdtKind::Struct => {
                        let mut any = false;
                        for (i, c) in def.components.iter().enumerate() {
                            let ct = self.p.types.subst(*c, &subst);
                            let cc = self.cty(ct);
                            let _ = writeln!(b, "    {cc} c{i};");
                            any = true;
                        }
                        let ftys: Vec<TyId> = def.fields.iter().map(|f| self.p.types.subst(f.ty, &subst)).collect();
                        for i in field_order(self.p, *a, &ftys) {
                            if ftys[i] == VOID {
                                continue;
                            }
                            let fc = self.cty(ftys[i]);
                            let _ = writeln!(b, "    {fc} f{i}; /* {} */", def.fields[i].name);
                            any = true;
                        }
                        if !any {
                            b.push_str("    uint8_t empty;\n");
                        }
                    }
                    AdtKind::Enum { .. } => {
                        let tag = match crate::sema::layout::tag_bytes(def.variants.len()) {
                            1 => "uint8_t",
                            2 => "uint16_t",
                            _ => "uint32_t",
                        };
                        let _ = writeln!(b, "    {tag} tag;\n    union {{");
                        for (vi, v) in def.variants.iter().enumerate() {
                            if v.fields.is_empty() {
                                continue;
                            }
                            b.push_str("        struct {");
                            for (fi, (_, ft)) in v.fields.iter().enumerate() {
                                let ft = self.p.types.subst(*ft, &subst);
                                let fc = self.cty(ft);
                                let _ = write!(b, " {fc} f{fi};");
                            }
                            let _ = writeln!(b, " }} v{vi}; /* {} */", v.name);
                        }
                        b.push_str("    } u;\n");
                    }
                    AdtKind::Distinct(_) => {}
                }
            }
            _ => b.push_str("    uint8_t empty;\n"),
        }
        b
    }

    // ----- drop glue -------------------------------------------------------

    /// The name of a function `void f(T *v)` that releases a value of type `ty`.
    pub fn drop_fn(&mut self, ty: TyId) -> String {
        if let Some(n) = self.drop_fns.get(&ty) {
            return n.clone();
        }
        let name = format!("vt_drop{}", ty.0);
        self.drop_fns.insert(ty, name.clone());
        let ct = self.cty(ty);
        let _ = writeln!(self.protos_out, "static void {name}({ct} *v);");
        let mut body = String::new();
        match self.p.types.kind(ty).clone() {
            TyKind::Adt(a, _) => {
                let def = self.p.adts[a.0 as usize].clone();
                let (_, subst) = self.p.adt_subst(ty).unwrap();
                match &def.kind {
                    AdtKind::Struct => {
                        if let Some(d) = def.deinit {
                            let gargs: Vec<GArg> = def.generics.iter().map(|g| subst[g]).collect();
                            let f = self.instance(d, gargs);
                            let _ = writeln!(body, "    {f}(v);");
                        }
                        for (i, fd) in def.fields.iter().enumerate().rev() {
                            let ft = self.p.types.subst(fd.ty, &subst);
                            if self.p.needs_drop(ft) {
                                let df = self.drop_fn(ft);
                                let _ = writeln!(body, "    {df}(&v->f{i});");
                            }
                        }
                        for (i, c) in def.components.iter().enumerate().rev() {
                            let ct = self.p.types.subst(*c, &subst);
                            if self.p.needs_drop(ct) {
                                let df = self.drop_fn(ct);
                                let _ = writeln!(body, "    {df}(&v->c{i});");
                            }
                        }
                    }
                    AdtKind::Enum { .. } => {
                        body.push_str("    switch (v->tag) {\n");
                        for (vi, var) in def.variants.iter().enumerate() {
                            let mut lines = String::new();
                            for (fi, (_, ft)) in var.fields.iter().enumerate() {
                                let ft = self.p.types.subst(*ft, &subst);
                                if self.p.needs_drop(ft) {
                                    let df = self.drop_fn(ft);
                                    let _ = writeln!(lines, "        {df}(&v->u.v{vi}.f{fi});");
                                }
                            }
                            if !lines.is_empty() {
                                let _ = writeln!(body, "    case {vi}:\n{lines}        break;");
                            }
                        }
                        body.push_str("    default: break;\n    }\n");
                    }
                    AdtKind::Distinct(inner) => {
                        let inner = self.p.types.subst(*inner, &subst);
                        if self.p.needs_drop(inner) {
                            let df = self.drop_fn(inner);
                            let _ = writeln!(body, "    {df}(v);");
                        }
                    }
                }
            }
            TyKind::Optional(e) => {
                let df = self.drop_fn(e);
                let _ = writeln!(body, "    if (v->some) {df}(&v->value);");
            }
            TyKind::Result(t, e) => {
                if self.p.needs_drop(t) {
                    let df = self.drop_fn(t);
                    let _ = writeln!(body, "    if (!v->is_err) {df}(&v->u.ok);");
                }
                if self.p.needs_drop(e) {
                    let df = self.drop_fn(e);
                    let _ = writeln!(body, "    if (v->is_err) {df}(&v->u.err);");
                }
            }
            TyKind::Array(e, Len::Known(n)) => {
                let df = self.drop_fn(e);
                let _ = writeln!(body, "    for (size_t i = {n}; i > 0; i--) {df}(&v->v[i - 1]);");
            }
            TyKind::Task(r) => {
                // An unawaited task is joined so its thread never outlives the program's data.
                let _ = writeln!(body, "    if (*v) {{ vt_task_join(*v);");
                if self.p.needs_drop(r) {
                    let rc = self.cty(r);
                    let df = self.drop_fn(r);
                    let _ = writeln!(body, "        {df}(({rc}*)vt_task_result(*v));");
                }
                let _ = writeln!(body, "        vt_task_free(*v); *v = 0; }}");
            }
            _ => {}
        }
        let _ = writeln!(self.funcs_out, "static void {name}({ct} *v) {{\n    (void)v;\n{body}}}\n");
        name
    }

    // ----- interfaces --------------------------------------------------------

    fn vtable_type(&mut self, iface: IfaceId) -> String {
        let name = format!("vt_vtable_{}_{}", sanitize(&self.p.ifaces[iface.0 as usize].name), iface.0);
        let key = format!("vtable:{}", iface.0);
        if self.ty_names.values().any(|v| *v == key) {
            return name;
        }
        self.ty_names.insert(TyId(u32::MAX - iface.0), key);
        let def = self.p.ifaces[iface.0 as usize].clone();
        let mut body = String::new();
        let self_ty = self.p.types.intern(TyKind::Param(def.self_param));
        for m in &def.methods {
            let md = self.p.funcs[m.0 as usize].clone();
            let ret = if md.ret == VOID {
                "void".into()
            } else if self.p.types.mentions_param(md.ret, def.self_param) || self.p.types.has_params(md.ret) {
                "void".to_string()
            } else {
                self.ret_ctype(&md, &HashMap::new())
            };
            let mut ps = vec!["void *self".to_string()];
            for prm in &md.params {
                if self.p.types.has_params(prm.ty) {
                    ps.push("void *".into());
                    continue;
                }
                let ct = self.cty(prm.ty);
                ps.push(match self.pass_of(prm.mode, prm.ty) {
                    Pass::Ptr => format!("{ct} *"),
                    Pass::Value => ct,
                });
            }
            let _ = writeln!(body, "    {ret} (*{})({});", sanitize(&md.name), ps.join(", "));
        }
        let _ = self_ty;
        if body.is_empty() {
            body.push_str("    void *unused;\n");
        }
        let _ = writeln!(self.types_out, "typedef struct {name} {{\n{body}}} {name};");
        name
    }

    /// A vtable instance for `ty` implementing `iface`.
    pub fn vtable(&mut self, iface: IfaceId, ty: TyId) -> String {
        if let Some(n) = self.vtables.get(&(iface, ty)) {
            return n.clone();
        }
        let vt = self.vtable_type(iface);
        let name = format!("vt_vtbl{}_{}", iface.0, ty.0);
        self.vtables.insert((iface, ty), name.clone());
        let methods = self.p.ifaces[iface.0 as usize].methods.clone();
        let mut entries = Vec::new();
        for m in methods {
            let w = self.dyn_wrapper(iface, m, ty);
            entries.push(w);
        }
        let _ = writeln!(self.globals_out, "static const {vt} {name} = {{ {} }};", if entries.is_empty() { "0".into() } else { entries.join(", ") });
        name
    }

    /// `ret wrapper(void *self, args...)` calling the concrete method.
    fn dyn_wrapper(&mut self, iface: IfaceId, method: FuncId, ty: TyId) -> String {
        let (target, gargs) = self.resolve_iface_method(iface, method, ty, &[]);
        let key = (target, gargs.clone());
        if let Some(n) = self.dyn_wrappers.get(&key) {
            return n.clone();
        }
        let callee = self.instance(target, gargs.clone());
        let name = self.fresh("vt_dynw");
        self.dyn_wrappers.insert(key, name.clone());
        let md = self.p.funcs[method.0 as usize].clone();
        let td = self.p.funcs[target.0 as usize].clone();
        let tsubst = self.subst_for(target, &gargs);
        let ret = self.ret_ctype(&td, &tsubst);
        let ct = self.cty(ty);
        let mut ps = vec!["void *self".to_string()];
        let mut args = Vec::new();
        let recv_mode = td.receiver.unwrap_or(ParamMode::Borrow);
        args.push(match self.pass_of(recv_mode, ty) {
            Pass::Ptr => format!("({ct}*)self"),
            Pass::Value => format!("*({ct}*)self"),
        });
        for (i, prm) in td.params.iter().enumerate() {
            let t = self.p.types.subst(prm.ty, &tsubst);
            let pc = self.cty(t);
            let decl = match self.pass_of(prm.mode, t) {
                Pass::Ptr => format!("{pc} *a{i}"),
                Pass::Value => format!("{pc} a{i}"),
            };
            ps.push(decl);
            args.push(format!("a{i}"));
        }
        let _ = md;
        let call = format!("{callee}({})", args.join(", "));
        let body = if ret == "void" { format!("{call};") } else { format!("return {call};") };
        let _ = writeln!(self.protos_out, "static {ret} {name}({});", ps.join(", "));
        let _ = writeln!(self.funcs_out, "static {ret} {name}({}) {{ {body} }}\n", ps.join(", "));
        name
    }

    /// Finds the implementation of interface method `method` for `self_ty`.
    pub fn resolve_iface_method(&mut self, iface: IfaceId, method: FuncId, self_ty: TyId, extra: &[GArg]) -> (FuncId, Vec<GArg>) {
        let mname = self.p.funcs[method.0 as usize].name.clone();
        if let Some((imp, _)) = crate::sema::collect::find_impl(self.p, iface, self_ty) {
            if let Some(f) = self.p.impls[imp.0 as usize].methods.get(&mname).copied() {
                let mut gargs = self.p.method_gargs(f, self_ty);
                gargs.extend_from_slice(extra);
                return (f, gargs);
            }
        }
        // Default method from the interface body.
        let mut gargs = vec![GArg::Ty(self_ty)];
        gargs.extend_from_slice(extra);
        (method, gargs)
    }

    // ----- globals ------------------------------------------------------------

    pub fn global(&mut self, g: GlobalId) -> String {
        let def = self.p.globals[g.0 as usize].clone();
        let name = format!("vt_g{}_{}", g.0, sanitize(&def.name));
        if !self.globals_done.insert(g) {
            return name;
        }
        let ct = self.cty(def.ty);
        let qual = if def.mutable { "static " } else { "static const " };
        match &def.value {
            Some(v) if self.const_initializer(v, def.ty).is_some() => {
                let init = self.const_initializer(v, def.ty).unwrap();
                let _ = writeln!(self.globals_out, "{qual}{ct} {name} = {init};");
            }
            _ => {
                let _ = writeln!(self.globals_out, "static {ct} {name};");
                if let Some(init) = def.init.clone() {
                    let code = func::global_init_expr(self, &init);
                    let _ = writeln!(self.global_inits, "    {name} = {code};");
                }
            }
        }
        name
    }

    fn const_initializer(&mut self, v: &Value, ty: TyId) -> Option<String> {
        Some(match (v, self.p.types.kind(ty).clone()) {
            (Value::Int(i), TyKind::Int(it)) => int_literal(*i, it),
            (Value::Int(i), TyKind::Adt(..)) => format!("{i}"),
            (Value::Float(f), _) => float_literal(*f),
            (Value::Bool(b), _) => (if *b { "1" } else { "0" }).into(),
            (Value::Char(c), _) => format!("{c}u"),
            (Value::Str(s), _) => format!("{{ (const uint8_t*){}, {} }}", c_string(s), s.len()),
            (Value::Array(items), TyKind::Array(e, _)) => {
                let parts: Option<Vec<String>> = items.iter().map(|x| self.const_initializer(x, e)).collect();
                format!("{{ {{ {} }} }}", parts?.join(", "))
            }
            _ => return None,
        })
    }
}

pub(crate) fn int_ctype(i: IntTy) -> &'static str {
    match i {
        IntTy::I8 => "int8_t",
        IntTy::I16 => "int16_t",
        IntTy::I32 => "int32_t",
        IntTy::I64 => "int64_t",
        IntTy::Isize => "intptr_t",
        IntTy::U8 => "uint8_t",
        IntTy::U16 => "uint16_t",
        IntTy::U32 => "uint32_t",
        IntTy::U64 => "uint64_t",
        IntTy::Usize => "size_t",
    }
}

/// Short names used by the runtime's checked-arithmetic helpers.
pub(crate) fn int_suffix(i: IntTy) -> &'static str {
    match i {
        IntTy::I8 => "i8",
        IntTy::I16 => "i16",
        IntTy::I32 => "i32",
        IntTy::I64 => "i64",
        IntTy::Isize => "isize",
        IntTy::U8 => "u8",
        IntTy::U16 => "u16",
        IntTy::U32 => "u32",
        IntTy::U64 => "u64",
        IntTy::Usize => "usize",
    }
}

pub(crate) fn int_literal(v: i128, it: IntTy) -> String {
    if it.signed() {
        if v == it.min() && it.bits() >= 32 {
            // `-2147483648` is a negated unsigned literal in C.
            return format!("({}{}-1)", v + 1, if it.bits() == 64 { "LL" } else { "" });
        }
        if it.bits() == 64 { format!("{v}LL") } else { format!("{v}") }
    } else if it.bits() == 64 {
        format!("{v}ULL")
    } else {
        format!("{v}u")
    }
}

pub(crate) fn float_literal(f: f64) -> String {
    if f.is_nan() {
        "(0.0/0.0)".into()
    } else if f.is_infinite() {
        if f > 0.0 { "(1.0/0.0)".into() } else { "(-1.0/0.0)".into() }
    } else if HEX_FLOATS.with(|h| h.get()) && f != 0.0 {
        hex_float(f)
    } else {
        let s = format!("{f:?}");
        if s.contains('.') || s.contains('e') || s.contains("inf") { s } else { format!("{s}.0") }
    }
}

/// `f` as an exact C hexadecimal float literal (finite and non-zero).
fn hex_float(f: f64) -> String {
    let bits = f.to_bits();
    let sign = if bits >> 63 == 1 { "-" } else { "" };
    let exp = ((bits >> 52) & 0x7ff) as i64;
    let mant = bits & ((1u64 << 52) - 1);
    let digits = format!("{mant:013x}");
    let digits = digits.trim_end_matches('0');
    let frac = if digits.is_empty() { String::new() } else { format!(".{digits}") };
    if exp == 0 {
        // Subnormal: 0.mantissa × 2^-1022.
        format!("{sign}0x0{frac}p-1022")
    } else {
        format!("{sign}0x1{frac}p{:+}", exp - 1023)
    }
}

#[cfg(test)]
mod hex_float_tests {
    use super::hex_float;

    #[test]
    fn hex_floats_are_exact() {
        assert_eq!(hex_float(1.0), "0x1p+0");
        assert_eq!(hex_float(-2.5), "-0x1.4p+1");
        assert_eq!(hex_float(0.1), "0x1.999999999999ap-4");
        assert_eq!(hex_float(1e301), "0x1.ddd4baa009303p+999");
        assert_eq!(hex_float(f64::MAX), "0x1.fffffffffffffp+1023");
        assert_eq!(hex_float(-5e-324), "-0x0.0000000000001p-1022");
    }
}
