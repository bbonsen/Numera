use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    MatMul,
    MatDiv,
    MatLDiv,
    MatPow,
    ElMul,
    ElDiv,
    ElLDiv,
    ElPow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    AndAnd,
    OrOr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Plus,
    Not,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f64),
    Str(String),
    /// Double-quoted string literal: like `Str`, but `["a" "b"]` makes a string array.
    DStr(String),
    Ident(String),
    /// Bare `:` inside an index, meaning "all".
    Colon,
    /// `end` inside an index.
    End,
    Matrix(Vec<Vec<Expr>>),
    Range(Box<Expr>, Option<Box<Expr>>, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Transpose(Box<Expr>),
    /// `f(args)` — a function call or an index, decided at runtime.
    Call(Box<Expr>, Vec<Expr>),
    /// `@(x, y) body`
    AnonFn(Vec<String>, Rc<Expr>),
    /// `@name`
    FuncHandle(String),
    /// `value.name` — a table column.
    Field(Box<Expr>, String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum LValue {
    Var(String),
    Index(String, Vec<Expr>),
    /// `T.name = …`
    Field(String, String),
    /// `~` in `[~, i] = max(x)`
    Ignore,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FuncDef {
    pub name: String,
    pub params: Vec<String>,
    pub outputs: Vec<String>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    Expr(Expr),
    Assign(Vec<LValue>, Expr),
    If(Vec<(Expr, Vec<Stmt>)>, Option<Vec<Stmt>>),
    For(String, Expr, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    Break,
    Continue,
    Return,
    Function(Rc<FuncDef>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub line: usize,
    /// `false` when the statement ends with `;`.
    pub print: bool,
}
