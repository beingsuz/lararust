use std::sync::Arc;

use php_rt::Value;

pub type Block = Vec<Stmt>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Concat,
    Eq,
    NotEq,
    Identical,
    NotIdentical,
    Lt,
    Le,
    Gt,
    Ge,
    Spaceship,
    And,
    Or,
    Xor,
    Coalesce,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Not,
    Neg,
    Plus,
    BitNot,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cast {
    Int,
    Float,
    Bool,
    String,
    Array,
    Object,
    Unset,
}

#[derive(Clone)]
pub enum ClassRef {
    Named(String),
    SelfRef,
    Static,
    Parent,
    Dynamic(Box<Expr>),
}

#[derive(Clone)]
pub enum Member {
    Static(String),
    Dynamic(Box<Expr>),
}

#[derive(Clone)]
pub struct Arg {
    pub name: Option<String>,
    pub value: Expr,
    pub spread: bool,
}

#[derive(Clone)]
pub struct Item {
    pub key: Option<Expr>,
    pub value: Expr,
    pub spread: bool,
}

#[derive(Clone)]
pub enum Part {
    Text(String),
    Expr(Expr),
}

#[derive(Clone)]
pub enum ListTarget {
    Skip,
    Item(Option<Expr>, Expr),
}

#[derive(Clone)]
pub struct FunctionName {
    pub qualified: String,
    pub builtin: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Include {
    Include,
    IncludeOnce,
    Require,
    RequireOnce,
}

#[derive(Clone)]
pub enum Callable {
    Function(String),
    Value(Box<Expr>),
    Method(Box<Expr>, String),
    Static(ClassRef, String),
}

#[derive(Clone)]
pub enum Expr {
    Lit(Value),
    Var(String),
    VarVar(Box<Expr>),
    This,
    Superglobal(String),
    Interp(Vec<Part>),
    Array(Vec<Item>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    InstanceOf(Box<Expr>, ClassRef),
    Unary(UnOp, Box<Expr>),
    Cast(Cast, Box<Expr>),
    Ternary(Box<Expr>, Option<Box<Expr>>, Box<Expr>),
    Assign(Box<Expr>, Box<Expr>),
    AssignRef(Box<Expr>, Box<Expr>),
    AssignOp(BinOp, Box<Expr>, Box<Expr>),
    IncDec { prefix: bool, increment: bool, target: Box<Expr> },
    Call(FunctionName, Vec<Arg>),
    CallValue(Box<Expr>, Vec<Arg>),
    MethodCall { object: Box<Expr>, method: Member, args: Vec<Arg>, nullsafe: bool },
    StaticCall { class: ClassRef, method: Member, args: Vec<Arg> },
    Prop { object: Box<Expr>, name: Member, nullsafe: bool },
    StaticProp(ClassRef, String),
    ClassConst(ClassRef, String),
    Const(String),
    New(ClassRef, Vec<Arg>),
    Closure(Arc<Function>),
    FirstClass(Callable),
    Match(Box<Expr>, Vec<(Option<Vec<Expr>>, Expr)>),
    Throw(Box<Expr>),
    Print(Box<Expr>),
    Seq(Vec<Expr>),
    Clone(Box<Expr>),
    Silence(Box<Expr>, bool),
    Index(Box<Expr>, Option<Box<Expr>>),
    List(Vec<ListTarget>),
    Include(Include, Box<Expr>),
    Isset(Vec<Expr>),
    Empty(Box<Expr>),
    Exit(Option<Box<Expr>>),
    MagicClass,
    Unsupported(String),
}

#[derive(Clone)]
pub struct Param {
    pub name: String,
    pub default: Option<Expr>,
    pub by_ref: bool,
    pub variadic: bool,
    pub type_name: Option<String>,
}

#[derive(Clone)]
pub enum Body {
    Block(Block),
    Expr(Expr),
}

#[derive(Clone)]
pub struct Function {
    pub params: Vec<Param>,
    pub uses: Vec<(String, bool)>,
    pub body: Body,
    pub is_static: bool,
    pub arrow: bool,
    pub generator: bool,
    pub free: Vec<String>,
    pub return_type: Option<String>,
    pub meta: std::sync::OnceLock<(&'static [php_rt::class::ParamMeta], Option<&'static str>)>,
}

#[derive(Clone)]
pub struct Catch {
    pub classes: Vec<String>,
    pub var: Option<String>,
    pub body: Block,
}

#[derive(Clone)]
pub enum Stmt {
    Expr(Expr),
    Echo(Vec<Expr>),
    Text(String),
    Block(Block),
    If(Vec<(Option<Expr>, Block)>),
    Foreach { subject: Expr, key: Option<Expr>, value: Expr, by_ref: bool, body: Block },
    While(Expr, Block),
    DoWhile(Block, Expr),
    For { init: Vec<Expr>, cond: Vec<Expr>, update: Vec<Expr>, body: Block },
    Switch(Expr, Vec<(Option<Expr>, Block)>),
    Try { body: Block, catches: Vec<Catch>, finally: Option<Block> },
    Break(usize),
    Continue(usize),
    Return(Option<Expr>),
    Unset(Vec<Expr>),
    Global(Vec<String>),
    Static(Vec<(String, Option<Expr>, String)>),
    Const(Vec<(String, Expr)>),
    Unsupported(String),
}
