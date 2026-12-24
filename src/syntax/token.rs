//! Tokens. A token is a kind plus a byte span into the source; literal text is
//! sliced from the source on demand, so lexing allocates only the token vector.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span {
            start: start as u32,
            end: end as u32,
        }
    }

    pub fn to(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }

    pub fn len(self) -> u32 {
        self.end - self.start
    }

    pub fn is_empty(self) -> bool {
        self.end == self.start
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tk {
    // Literals and names.
    Ident,
    Int,
    Float,
    Str,
    Char,
    DocComment,
    // Keywords.
    Module,
    Use,
    As,
    Func,
    Return,
    When,
    Else,
    While,
    Each,
    In,
    Break,
    Continue,
    Match,
    Yield,
    Defer,
    Try,
    Fail,
    Type,
    Alias,
    With,
    Interface,
    Impl,
    For,
    Enum,
    Const,
    Var,
    Static,
    Public,
    Private,
    Internal,
    Property,
    Init,
    Deinit,
    SelfKw,
    Claim,
    Mut,
    Own,
    Ref,
    Region,
    By,
    Compile,
    Require,
    Ensure,
    Assert,
    Unsafe,
    Extern,
    Export,
    Spawn,
    Await,
    True,
    False,
    None,
    Null,
    Is,
    Test,
    // Punctuation.
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Semi,
    Dot,
    DotDot,
    DotDotEq,
    Arrow,
    FatArrow,
    Eq,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusWrap,
    MinusWrap,
    StarWrap,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Bang,
    AndAnd,
    OrOr,
    Shl,
    Shr,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    Question,
    QuestionQuestion,
    At,
    Eof,
}

impl Tk {
    pub fn keyword(text: &str) -> Option<Tk> {
        Some(match text {
            "module" => Tk::Module,
            "use" => Tk::Use,
            "as" => Tk::As,
            "func" => Tk::Func,
            "return" => Tk::Return,
            "when" => Tk::When,
            "else" => Tk::Else,
            "while" => Tk::While,
            "each" => Tk::Each,
            "in" => Tk::In,
            "break" => Tk::Break,
            "continue" => Tk::Continue,
            "match" => Tk::Match,
            "yield" => Tk::Yield,
            "defer" => Tk::Defer,
            "try" => Tk::Try,
            "fail" => Tk::Fail,
            "type" => Tk::Type,
            "alias" => Tk::Alias,
            "with" => Tk::With,
            "interface" => Tk::Interface,
            "impl" => Tk::Impl,
            "for" => Tk::For,
            "enum" => Tk::Enum,
            "const" => Tk::Const,
            "var" => Tk::Var,
            "static" => Tk::Static,
            "public" => Tk::Public,
            "private" => Tk::Private,
            "internal" => Tk::Internal,
            "property" => Tk::Property,
            "init" => Tk::Init,
            "deinit" => Tk::Deinit,
            "self" => Tk::SelfKw,
            "claim" => Tk::Claim,
            "mut" => Tk::Mut,
            "own" => Tk::Own,
            "ref" => Tk::Ref,
            "region" => Tk::Region,
            "by" => Tk::By,
            "compile" => Tk::Compile,
            "require" => Tk::Require,
            "ensure" => Tk::Ensure,
            "assert" => Tk::Assert,
            "unsafe" => Tk::Unsafe,
            "extern" => Tk::Extern,
            "export" => Tk::Export,
            "spawn" => Tk::Spawn,
            "await" => Tk::Await,
            "true" => Tk::True,
            "false" => Tk::False,
            "none" => Tk::None,
            "null" => Tk::Null,
            "is" => Tk::Is,
            "test" => Tk::Test,
            _ => return None,
        })
    }

    pub fn is_keyword(self) -> bool {
        (self as u8) >= (Tk::Module as u8) && (self as u8) <= (Tk::Test as u8)
    }

    /// How the token is written, for diagnostics.
    pub fn describe(self) -> &'static str {
        match self {
            Tk::Ident => "identifier",
            Tk::Int => "integer literal",
            Tk::Float => "float literal",
            Tk::Str => "string literal",
            Tk::Char => "character literal",
            Tk::DocComment => "doc comment",
            Tk::Module => "`module`",
            Tk::Use => "`use`",
            Tk::As => "`as`",
            Tk::Func => "`func`",
            Tk::Return => "`return`",
            Tk::When => "`when`",
            Tk::Else => "`else`",
            Tk::While => "`while`",
            Tk::Each => "`each`",
            Tk::In => "`in`",
            Tk::Break => "`break`",
            Tk::Continue => "`continue`",
            Tk::Match => "`match`",
            Tk::Yield => "`yield`",
            Tk::Defer => "`defer`",
            Tk::Try => "`try`",
            Tk::Fail => "`fail`",
            Tk::Type => "`type`",
            Tk::Alias => "`alias`",
            Tk::With => "`with`",
            Tk::Interface => "`interface`",
            Tk::Impl => "`impl`",
            Tk::For => "`for`",
            Tk::Enum => "`enum`",
            Tk::Const => "`const`",
            Tk::Var => "`var`",
            Tk::Static => "`static`",
            Tk::Public => "`public`",
            Tk::Private => "`private`",
            Tk::Internal => "`internal`",
            Tk::Property => "`property`",
            Tk::Init => "`init`",
            Tk::Deinit => "`deinit`",
            Tk::SelfKw => "`self`",
            Tk::Claim => "`claim`",
            Tk::Mut => "`mut`",
            Tk::Own => "`own`",
            Tk::Ref => "`ref`",
            Tk::Region => "`region`",
            Tk::By => "`by`",
            Tk::Compile => "`compile`",
            Tk::Require => "`require`",
            Tk::Ensure => "`ensure`",
            Tk::Assert => "`assert`",
            Tk::Unsafe => "`unsafe`",
            Tk::Extern => "`extern`",
            Tk::Export => "`export`",
            Tk::Spawn => "`spawn`",
            Tk::Await => "`await`",
            Tk::True => "`true`",
            Tk::False => "`false`",
            Tk::None => "`none`",
            Tk::Null => "`null`",
            Tk::Is => "`is`",
            Tk::Test => "`test`",
            Tk::LParen => "`(`",
            Tk::RParen => "`)`",
            Tk::LBracket => "`[`",
            Tk::RBracket => "`]`",
            Tk::Comma => "`,`",
            Tk::Colon => "`:`",
            Tk::Semi => "`;`",
            Tk::Dot => "`.`",
            Tk::DotDot => "`..`",
            Tk::DotDotEq => "`..=`",
            Tk::Arrow => "`->`",
            Tk::FatArrow => "`=>`",
            Tk::Eq => "`=`",
            Tk::EqEq => "`==`",
            Tk::NotEq => "`!=`",
            Tk::Lt => "`<`",
            Tk::Le => "`<=`",
            Tk::Gt => "`>`",
            Tk::Ge => "`>=`",
            Tk::Plus => "`+`",
            Tk::Minus => "`-`",
            Tk::Star => "`*`",
            Tk::Slash => "`/`",
            Tk::Percent => "`%`",
            Tk::PlusWrap => "`+%`",
            Tk::MinusWrap => "`-%`",
            Tk::StarWrap => "`*%`",
            Tk::Amp => "`&`",
            Tk::Pipe => "`|`",
            Tk::Caret => "`^`",
            Tk::Tilde => "`~`",
            Tk::Bang => "`!`",
            Tk::AndAnd => "`&&`",
            Tk::OrOr => "`||`",
            Tk::Shl => "`<<`",
            Tk::Shr => "`>>`",
            Tk::PlusEq => "`+=`",
            Tk::MinusEq => "`-=`",
            Tk::StarEq => "`*=`",
            Tk::SlashEq => "`/=`",
            Tk::PercentEq => "`%=`",
            Tk::AmpEq => "`&=`",
            Tk::PipeEq => "`|=`",
            Tk::CaretEq => "`^=`",
            Tk::ShlEq => "`<<=`",
            Tk::ShrEq => "`>>=`",
            Tk::Question => "`?`",
            Tk::QuestionQuestion => "`??`",
            Tk::At => "`@`",
            Tk::Eof => "end of file",
        }
    }
}

/// The token follows a line break.
pub const NL_BEFORE: u8 = 1;
/// The token is preceded by whitespace or a comment (not "joined" to the previous token).
pub const SPACE_BEFORE: u8 = 2;

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub kind: Tk,
    pub flags: u8,
    pub span: Span,
}

impl Token {
    pub fn nl_before(&self) -> bool {
        self.flags & NL_BEFORE != 0
    }

    /// `[` written directly after the previous token (`xs[0]`, `span[u8]`) rather than
    /// after whitespace (`each x in xs [`).
    pub fn joined(&self) -> bool {
        self.flags & (SPACE_BEFORE | NL_BEFORE) == 0
    }
}
