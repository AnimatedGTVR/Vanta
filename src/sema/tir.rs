//! The typed intermediate representation (TIR): names resolved, every
//! expression typed, implicit conversions explicit. Backends consume this.

use super::types::{AdtId, GArg, IfaceId, ParamId, TyId};
use crate::diag::FileId;
use crate::syntax::ast::{BinOp, ParamMode, UnOp};
use crate::syntax::token::Span;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FuncId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlobalId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModuleId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ImplId(pub u32);

/// A compile-time value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i128),
    Float(f64),
    Bool(bool),
    Char(u32),
    Str(Vec<u8>),
    Array(Vec<Value>),
    Struct(Vec<Value>),
    Void,
}

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub ty: TyId,
    pub span: Span,
    pub param: Option<ParamMode>,
    /// Declared by `each ref` or a `ref` binding: a view of another place.
    pub is_ref: bool,
    pub used: bool,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: TyId,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CastKind {
    /// Integer to integer; checked for range unless widening.
    Int,
    IntToFloat,
    /// Float to integer; checked for range and NaN.
    FloatToInt,
    Float,
    /// Integer to integer, truncating or reinterpreting (`bitcast`, `truncate`).
    IntWrap,
    CharToInt,
    IntToChar,
    BoolToInt,
    /// Pointer to pointer, or pointer to/from usize (unsafe).
    Ptr,
    /// Distinct type to/from its representation.
    Distinct,
    EnumToInt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    SizeOf(TyId),
    AlignOf(TyId),
    /// `.len()` of an array, span or str.
    Len,
    /// `.as_ptr()` of an array, span or str.
    AsPtr,
    /// Optional or result `.unwrap()`; panics on none/error.
    Unwrap,
    IsSome,
    IsNone,
    IsOk,
    IsErr,
    /// `span.from_raw(ptr, len)` — unsafe.
    SpanFromRaw,
    /// `str.from_raw(ptr, len)` — unsafe, unchecked UTF-8.
    StrFromRaw,
    /// `ptr.offset(n)` — unsafe pointer arithmetic.
    PtrOffset,
    PtrIsNull,
    /// `addr(place)` — the address of a place as a raw pointer.
    Addr,
    /// `panic("message")`
    Panic,
    /// Bytes of a str as a span[u8].
    StrBytes,
    /// `str.from_bytes(span)`: validates UTF-8, returns `str?`.
    StrFromBytes,
    /// `zeroed[T]()` — an all-zero value (unsafe for types with invariants).
    Zeroed(TyId),
    /// `uninit[T]()`
    Volatile,
    VolatileLoad,
    VolatileStore,
    /// `str == str`
    StrEq,
    /// `str.compare(other)` -> i32
    StrCompare,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(i128),
    Float(f64),
    Bool(bool),
    Char(u32),
    Str(Vec<u8>),
    None,
    Null,
    Void,
    Local(LocalId),
    Global(GlobalId),
    Func(FuncId, Vec<GArg>),
    /// A const generic parameter used as a value.
    ConstParam(ParamId),
    /// A field of a struct (index into the adt's declared fields).
    Field(Box<Expr>, u32),
    /// The embedded component `idx` of a composite type.
    Component(Box<Expr>, u32),
    /// Payload field `field` of enum variant `variant` (valid after a successful match).
    VariantField(Box<Expr>, u32, u32),
    /// Bounds-checked index into an array or span.
    Index(Box<Expr>, Box<Expr>),
    /// Unchecked pointer index (unsafe).
    PtrIndex(Box<Expr>, Box<Expr>),
    /// Byte of a str.
    StrIndex(Box<Expr>, Box<Expr>),
    /// `base[lo..hi]` of an array, span or str.
    Slice {
        base: Box<Expr>,
        lo: Option<Box<Expr>>,
        hi: Option<Box<Expr>>,
        inclusive: bool,
    },
    /// Reads through a reference or pointer.
    Deref(Box<Expr>),
    /// A reference to a place (`ref x`, auto-borrow for `mut` parameters).
    RefOf(Box<Expr>),
    /// View of an array place as a span.
    ArrayToSpan(Box<Expr>),
    Call {
        func: FuncId,
        gargs: Vec<GArg>,
        args: Vec<Expr>,
    },
    /// A call of an interface method on a type parameter, resolved per instance.
    CallIface {
        iface: IfaceId,
        method: u32,
        self_ty: TyId,
        iface_args: Vec<GArg>,
        args: Vec<Expr>,
    },
    /// Dynamic dispatch through `dyn[I]`.
    CallDyn {
        iface: IfaceId,
        method: u32,
        args: Vec<Expr>,
    },
    CallPtr(Box<Expr>, Vec<Expr>),
    Builtin(Builtin, Vec<Expr>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Cast(Box<Expr>, CastKind),
    /// Lossless implicit integer/float widening.
    Widen(Box<Expr>),
    WrapSome(Box<Expr>),
    WrapOk(Box<Expr>),
    WrapErr(Box<Expr>),
    Struct {
        adt: AdtId,
        gargs: Vec<GArg>,
        fields: Vec<Expr>,
        components: Vec<Expr>,
    },
    Variant {
        adt: AdtId,
        gargs: Vec<GArg>,
        variant: u32,
        fields: Vec<Expr>,
    },
    Array(Vec<Expr>),
    ArrayRepeat(Box<Expr>, u64),
    Match(Box<Expr>, Vec<Arm>),
    /// `value is pattern` — bindings are assigned when it evaluates to true.
    Is(Box<Expr>, Box<Pattern>),
    /// `try e` — propagate the error, evaluate to the success value.
    Try(Box<Expr>),
    Coalesce(Box<Expr>, Box<Expr>),
    /// `a + b` on strings: a new heap `String`.
    StrConcat(Box<Expr>, Box<Expr>),
    Spawn {
        func: FuncId,
        gargs: Vec<GArg>,
        args: Vec<Expr>,
    },
    Await(Box<Expr>),
    /// A block evaluated for the value it yields.
    Block(Box<Block>),
    /// Conversion of a concrete value to `dyn[I]`.
    ToDyn(Box<Expr>, IfaceId, TyId),
    /// A value moved out of a local (the local's drop flag is cleared).
    Move(LocalId),
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub patterns: Vec<Pattern>,
    pub guard: Option<Expr>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Pattern {
    Wildcard,
    Bind(LocalId),
    Int(i128),
    Bool(bool),
    Char(u32),
    Str(Vec<u8>),
    Float(f64),
    Range { lo: i128, hi: i128, inclusive: bool },
    None,
    Some(Box<Pattern>),
    Ok(Box<Pattern>),
    Err(Box<Pattern>),
    Variant { variant: u32, fields: Vec<Pattern> },
}

#[derive(Clone, Debug, Default)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    /// Locals declared directly in this block, in declaration order (dropped in reverse).
    pub locals: Vec<LocalId>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TacticKind {
    Inline,
    NoInline,
    Hot,
    Cold,
    Simd,
    Parallel,
    Reduce,
    Unroll(u32),
    Fuse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReduceOp {
    Add,
    Mul,
    Min,
    Max,
    And,
    Or,
    Xor,
}

#[derive(Clone, Debug)]
pub enum IterKind {
    /// `lo..hi`
    Range { lo: Expr, hi: Expr, inclusive: bool },
    /// Arrays and spans (and types viewed as spans).
    Span(Expr),
    /// Characters of a str.
    Chars(Expr),
    /// A value with `func next(mut self) -> T?`.
    Iterator { value: Expr, next: FuncId, gargs: Vec<GArg> },
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let(LocalId, Option<Expr>),
    Assign(Expr, Expr),
    /// `place op= value`
    OpAssign(BinOp, Expr, Expr),
    Expr(Expr),
    Return(Option<Expr>),
    Yield(Expr),
    Fail(Expr),
    Break,
    Continue,
    Defer(Block),
    When(Expr, Block, Option<Block>),
    While(Expr, Block, Vec<TacticKind>),
    Each {
        index: Option<LocalId>,
        value: LocalId,
        by_ref: bool,
        iter: IterKind,
        body: Block,
        tactics: Vec<TacticKind>,
    },
    Claim(Block),
    Region {
        name: String,
        body: Block,
        output: Option<LocalId>,
        tactics: Vec<TacticKind>,
        /// Validated reduction: accumulator and operator, for `by reduce`.
        reduction: Option<(LocalId, ReduceOp)>,
    },
    Unsafe(Block),
    Assert(Expr, Option<Expr>, String),
    Block(Block),
    /// Runtime check of a contract clause (`require`/`ensure`).
    Contract(Expr, String),
}

#[derive(Clone, Debug, Default)]
pub struct Effects {
    /// Calls an `extern` function, a function with unsafe code, or reads/writes a `var` global.
    pub impure: bool,
    /// Performs I/O or other side effects observable outside the program.
    pub io: bool,
    pub allocates: bool,
    pub spawns: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FuncKind {
    Normal,
    Method,
    Static,
    Init,
    Deinit,
    Getter,
    Setter,
    InterfaceMethod,
    Test,
}

#[derive(Clone, Debug)]
pub struct ParamDef {
    pub name: String,
    pub ty: TyId,
    pub mode: ParamMode,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct FuncDef {
    pub name: String,
    /// Fully qualified, for diagnostics and symbol names: `std.io.print`, `Entity.damage`.
    pub path: String,
    pub module: ModuleId,
    pub file: FileId,
    pub span: Span,
    pub kind: FuncKind,
    pub owner: Option<AdtId>,
    pub iface: Option<IfaceId>,
    pub generics: Vec<ParamId>,
    /// Receiver (self) mode for methods; `self` is local 0 when present.
    pub receiver: Option<ParamMode>,
    pub self_ty: Option<TyId>,
    pub params: Vec<ParamDef>,
    pub ret: TyId,
    pub error: Option<TyId>,
    pub is_extern: bool,
    pub is_export: bool,
    pub is_unsafe: bool,
    pub symbol: Option<String>,
    pub public: bool,
    pub tactics: Vec<TacticKind>,
    pub locals: Vec<Local>,
    pub body: Option<Block>,
    pub effects: Effects,
    /// The function body could be evaluated at compile time.
    pub doc: Option<String>,
    pub checked: bool,
    /// Index of the AST node for deferred body checking.
    pub ast: Option<AstRef>,
    pub test_name: Option<String>,
    /// Locals moved on some path (set by the move checker; need drop flags).
    pub moved_locals: Vec<LocalId>,
    /// The interface implementation this method belongs to.
    pub impl_of: Option<ImplId>,
}

#[derive(Clone, Copy, Debug)]
pub struct AstRef {
    pub module: ModuleId,
    pub file_index: u32,
    pub item: u32,
    pub member: Option<u32>,
    pub sub: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct FieldDef {
    pub name: String,
    pub ty: TyId,
    pub default: Option<Expr>,
    pub public: bool,
    pub private: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct VariantDef {
    pub name: String,
    pub fields: Vec<(Option<String>, TyId)>,
    pub value: i128,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct PropertyDef {
    pub name: String,
    pub ty: TyId,
    pub getter: Option<FuncId>,
    pub setter: Option<FuncId>,
}

#[derive(Clone, Debug)]
pub enum AdtKind {
    Struct,
    Enum { repr: TyId, has_payload: bool },
    Distinct(TyId),
}

#[derive(Clone, Debug)]
pub struct AdtDef {
    pub name: String,
    pub path: String,
    pub module: ModuleId,
    pub file: FileId,
    pub span: Span,
    pub kind: AdtKind,
    pub generics: Vec<ParamId>,
    pub fields: Vec<FieldDef>,
    pub components: Vec<TyId>,
    pub variants: Vec<VariantDef>,
    pub methods: HashMap<String, FuncId>,
    pub properties: Vec<PropertyDef>,
    pub init: Option<FuncId>,
    pub deinit: Option<FuncId>,
    pub is_extern: bool,
    pub public: bool,
    pub doc: Option<String>,
    /// `require` clauses on generic parameters, checked at instantiation.
    pub requires: Vec<(Expr, String)>,
}

#[derive(Clone, Debug)]
pub struct IfaceDef {
    pub name: String,
    pub path: String,
    pub module: ModuleId,
    pub span: Span,
    pub generics: Vec<ParamId>,
    /// The implicit `Self` parameter of the interface.
    pub self_param: ParamId,
    pub methods: Vec<FuncId>,
    /// Whether each method has a default body.
    pub defaults: Vec<bool>,
    pub public: bool,
    pub doc: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ImplDef {
    pub iface: IfaceId,
    pub iface_args: Vec<GArg>,
    pub target: TyId,
    pub generics: Vec<ParamId>,
    pub methods: HashMap<String, FuncId>,
    pub module: ModuleId,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct GlobalDef {
    pub name: String,
    pub path: String,
    pub ty: TyId,
    pub module: ModuleId,
    pub span: Span,
    /// Constants have a compile-time value and are inlined.
    pub value: Option<Value>,
    pub init: Option<Expr>,
    /// Where the initializer is written, for errors found when it is evaluated.
    pub init_span: Option<(FileId, Span)>,
    pub mutable: bool,
    pub public: bool,
    pub doc: Option<String>,
}

#[derive(Clone, Debug)]
pub struct GenericParamDef {
    pub name: String,
    pub bounds: Vec<IfaceId>,
    /// For const parameters: the value type.
    pub const_ty: Option<TyId>,
    pub span: Span,
}
