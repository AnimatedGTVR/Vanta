//! The syntax tree produced by the parser. Names are resolved and types are
//! checked later, in `sema`, which lowers this tree to the typed IR.

use super::token::Span;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct File {
    pub module: Option<(Vec<Ident>, Span)>,
    pub doc: Option<String>,
    pub uses: Vec<Use>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub struct Use {
    /// True for a dependency declaration (`use`), false for an import (`using`).
    pub dependency: bool,
    pub path: Vec<Ident>,
    pub alias: Option<Ident>,
    /// `use engine.core [Entity, Transform]`
    pub names: Vec<Ident>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Vis {
    /// No modifier: visible within the package (same as `internal`).
    #[default]
    Default,
    Public,
    Private,
    Internal,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub kind: ItemKind,
    pub vis: Vis,
    pub doc: Option<String>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ItemKind {
    Func(Func),
    Type(TypeDecl),
    Enum(EnumDecl),
    Interface(InterfaceDecl),
    Impl(ImplDecl),
    Alias {
        name: Ident,
        generics: Vec<GenericParam>,
        ty: TypeExpr,
    },
    Const {
        name: Ident,
        ty: Option<TypeExpr>,
        value: Expr,
    },
    /// `var name: T = value` — a mutable global; access requires `unsafe`.
    Var {
        name: Ident,
        ty: TypeExpr,
        value: Option<Expr>,
    },
    /// `compile [ ... ]`: items and assertions evaluated at compile time.
    Compile(Vec<Item>),
    /// `compile when (cond) [ items ] else [ items ]`
    CompileWhen {
        cond: Expr,
        then: Vec<Item>,
        otherwise: Vec<Item>,
    },
    /// `assert cond, "message"` inside `compile [ ]`.
    StaticAssert {
        cond: Expr,
        message: Option<String>,
    },
    Test {
        name: String,
        body: Block,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ParamMode {
    /// Read-only borrow (the default).
    #[default]
    Borrow,
    /// Mutable borrow: `mut p: T` or inferred from `claim mut p` in the body.
    Mut,
    /// Ownership transfer: `own p: T`.
    Own,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: Ident,
    pub ty: TypeExpr,
    pub mode: ParamMode,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum GenericKind {
    /// `T: type` or `T: Ord + Eq` (bounds may be empty).
    Type(Vec<TypeExpr>),
    /// `N: usize`
    Const(TypeExpr),
}

#[derive(Clone, Debug)]
pub struct GenericParam {
    pub name: Ident,
    pub kind: GenericKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractKind {
    Require,
    Ensure,
}

#[derive(Clone, Debug)]
pub struct Contract {
    pub kind: ContractKind,
    pub cond: Expr,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Tactic {
    pub name: Ident,
    pub arg: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Body {
    Block(Block),
    Expr(Expr),
}

#[derive(Clone, Debug, Default)]
pub struct FuncFlags {
    pub is_static: bool,
    pub is_extern: bool,
    pub is_export: bool,
    pub is_unsafe: bool,
    /// `extern "name" func ...` or `export "name" func ...`: the C symbol.
    pub symbol: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: Ident,
    pub generics: Vec<GenericParam>,
    /// Explicit receiver mode: `func next(mut self)`.
    pub receiver: Option<(ParamMode, Span)>,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub error: Option<TypeExpr>,
    pub contracts: Vec<Contract>,
    pub body: Option<Body>,
    pub tactics: Vec<Tactic>,
    pub flags: FuncFlags,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeDeclKind {
    /// `type T [with A, B] [ members ]`
    Struct,
    /// `type T = A with B`
    Composite,
    /// `type T = distinct U`
    Distinct(TypeExpr),
}

#[derive(Clone, Debug)]
pub struct TypeDecl {
    pub name: Ident,
    pub generics: Vec<GenericParam>,
    pub components: Vec<TypeExpr>,
    pub contracts: Vec<Contract>,
    pub members: Vec<Member>,
    pub kind: TypeDeclKind,
    /// `extern type`: C-compatible layout, declared field order.
    pub is_extern: bool,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub vis: Vis,
    pub doc: Option<String>,
    pub kind: MemberKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum MemberKind {
    Field { name: Ident, ty: TypeExpr, default: Option<Expr> },
    Method(Func),
    Init(Func),
    Deinit(Block),
    Property { name: Ident, ty: TypeExpr, get: Option<Body>, set: Option<(Ident, Block)> },
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub name: Ident,
    /// Payload fields: `Circle(radius: f32)` or `Pair(i32, i32)`.
    pub fields: Vec<(Option<Ident>, TypeExpr)>,
    pub value: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub name: Ident,
    pub generics: Vec<GenericParam>,
    pub repr: Option<TypeExpr>,
    pub variants: Vec<Variant>,
    pub members: Vec<Member>,
}

#[derive(Clone, Debug)]
pub struct InterfaceDecl {
    pub name: Ident,
    pub generics: Vec<GenericParam>,
    pub methods: Vec<Func>,
}

#[derive(Clone, Debug)]
pub struct ImplDecl {
    pub generics: Vec<GenericParam>,
    pub interface: TypeExpr,
    pub target: TypeExpr,
    pub methods: Vec<Func>,
}

#[derive(Clone, Debug)]
pub struct TypeExpr {
    pub kind: TypeExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeArg {
    Type(TypeExpr),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub enum TypeExprKind {
    /// `foo.Bar`, `Vector[f32, 3]`, `T[N]` (an array when `T` is not generic), `ref[T]`.
    Path {
        path: Vec<Ident>,
        args: Option<Vec<TypeArg>>,
    },
    /// `T[N][M]` chains: an array suffix applied to a non-path type.
    Array {
        elem: Box<TypeExpr>,
        len: Box<Expr>,
    },
    Optional(Box<TypeExpr>),
    /// `func(i32, i32) -> i32`
    Func {
        params: Vec<TypeExpr>,
        ret: Option<Box<TypeExpr>>,
    },
    SelfType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    AddWrap,
    SubWrap,
    MulWrap,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Coalesce,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::AddWrap => "+%",
            BinOp::SubWrap => "-%",
            BinOp::MulWrap => "*%",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
            BinOp::Coalesce => "??",
        }
    }

    pub fn is_comparison(self) -> bool {
        matches!(self, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<Ident>,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(u128),
    Float(f64),
    Str(String),
    Char(u32),
    Bool(bool),
    None,
    Null,
    Ident(String),
    SelfValue,
    Field(Box<Expr>, Ident),
    /// `base[args]`: indexing, slicing, generic instantiation or a type.
    Index(Box<Expr>, Vec<Expr>),
    Call(Box<Expr>, Vec<Arg>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Cast(Box<Expr>, TypeExpr),
    Is(Box<Expr>, Box<Pattern>),
    Array(Vec<Expr>),
    /// `[value; count]`
    ArrayRepeat(Box<Expr>, Box<Expr>),
    Range {
        lo: Option<Box<Expr>>,
        hi: Option<Box<Expr>>,
        inclusive: bool,
    },
    Ref(Box<Expr>),
    Try(Box<Expr>),
    Match(Box<Expr>, Vec<MatchArm>),
    Spawn(Box<Expr>),
    Await(Vec<Expr>),
    /// `T?` written where a type is expected inside brackets (`alloc[u8?]`).
    OptionalType(Box<Expr>),
    /// A type written in an expression position, e.g. `sizeof[func() -> i32]`.
    TypeExpr(TypeExpr),
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    pub patterns: Vec<Pattern>,
    pub guard: Option<Expr>,
    pub body: ArmBody,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ArmBody {
    Expr(Expr),
    Block(Block),
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum PatternKind {
    /// `_` or `else`
    Wildcard,
    Literal(Box<Expr>),
    Range {
        lo: Box<Expr>,
        hi: Box<Expr>,
        inclusive: bool,
    },
    /// A name: a binding, a unit enum variant, `none`.
    Name(Vec<Ident>),
    /// `Circle(r)`, `some(v)`, `ok(v)`, `err(e)`, `Shape.Rect(w, h)`
    Variant(Vec<Ident>, Vec<Pattern>),
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Set,
    Op(BinOp),
}

#[derive(Clone, Debug)]
pub enum ElseBranch {
    Block(Block),
    When(Box<Stmt>),
}

#[derive(Clone, Debug)]
pub struct EachBinding {
    pub by_ref: bool,
    pub index: Option<Ident>,
    pub value: Ident,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Expr(Expr),
    /// `target = value`, `target += value`. A plain name that is not yet bound
    /// declares a new local that cannot change (`mut name = value` declares one that can).
    Assign {
        target: Expr,
        op: AssignOp,
        value: Expr,
    },
    /// `name: T = value`, `mut name = value`, `mut name: T = value`, `mut buf: u8[64]`.
    /// Without `mut` the variable cannot change after it is initialized.
    Decl {
        name: Ident,
        ty: Option<TypeExpr>,
        value: Option<Expr>,
        mutable: bool,
    },
    /// `const NAME = value` inside a function.
    Const {
        name: Ident,
        ty: Option<TypeExpr>,
        value: Expr,
    },
    /// `task name = spawn f(...)`
    Task {
        name: Ident,
        value: Expr,
    },
    Return(Option<Expr>),
    Yield(Expr),
    Fail(Expr),
    Break,
    Continue,
    Defer(Box<Stmt>),
    When {
        cond: Expr,
        then: Block,
        otherwise: Option<ElseBranch>,
    },
    While {
        cond: Expr,
        body: Block,
        tactics: Vec<Tactic>,
    },
    Each {
        binding: EachBinding,
        iter: Expr,
        body: Block,
        tactics: Vec<Tactic>,
    },
    Claim {
        mutable: bool,
        targets: Vec<Expr>,
        body: Block,
    },
    Region {
        name: Ident,
        body: Block,
        output: Option<Ident>,
        tactics: Vec<Tactic>,
    },
    Unsafe(Block),
    Assert {
        cond: Expr,
        message: Option<Expr>,
    },
    CompileWhen {
        cond: Expr,
        then: Block,
        otherwise: Option<Block>,
    },
    /// `compile [ assert ... ]` inside a function body.
    Compile(Block),
    Block(Block),
}
