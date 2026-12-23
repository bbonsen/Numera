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
    /// Imaginary literal `4i`.
    Imag(f64),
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
    /// `x'` — conjugate transpose.
    Transpose(Box<Expr>),
    /// `x.'` — transpose without conjugation.
    DotTranspose(Box<Expr>),
    /// `f(args)` — a function call or an index, decided at runtime.
    Call(Box<Expr>, Vec<Expr>),
    /// `@(x, y) body`
    AnonFn(Vec<String>, Rc<Expr>),
    /// `@name`
    FuncHandle(String),
    /// `value.name` — a struct field or table column.
    Field(Box<Expr>, String),
    /// `value.(expr)` — a field named by a string expression.
    DynField(Box<Expr>, Box<Expr>),
    /// `c{args}` — cell contents.
    CellIndex(Box<Expr>, Vec<Expr>),
    /// `{a, b; c, d}` — a cell array literal.
    Cell(Vec<Vec<Expr>>),
    /// Source column (1-based) of the wrapped expression, for error carets. Transparent:
    /// only [`crate::parser::parse_with_positions`] produces it.
    At(usize, Box<Expr>),
}

impl Expr {
    /// The expression without its position wrapper.
    pub fn strip(&self) -> &Expr {
        match self {
            Expr::At(_, e) => e.strip(),
            e => e,
        }
    }
}

/// One step of an assignment target: `(i)`, `{i}`, `.name` or `.(expr)`.
#[derive(Clone, Debug, PartialEq)]
pub enum Access {
    Paren(Vec<Expr>),
    Brace(Vec<Expr>),
    Field(String),
    DynField(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub enum LValue {
    Var(String),
    /// `x(i) = …`, `s.a.b = …`, `c{2}.name(3) = …`
    Path(String, Vec<Access>),
    /// `~` in `[~, i] = max(x)`
    Ignore,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FuncDef {
    pub name: String,
    pub params: Vec<String>,
    pub outputs: Vec<String>,
    pub body: Vec<Stmt>,
    /// The body calls `inputname`: calls of this function keep their argument names.
    pub uses_inputname: bool,
}

/// A `classdef` block: a value class, or a handle class (`classdef Name < handle`).
#[derive(Clone, Debug, PartialEq)]
pub struct ClassDef {
    pub name: String,
    /// The classes after `<` (`handle` included).
    pub supers: Vec<String>,
    pub props: Vec<PropDef>,
    /// Ordinary methods, the constructor (named like the class) among them.
    pub methods: Vec<Rc<FuncDef>>,
    /// Methods in a `methods (Static)` block: `Name.method(args)`.
    pub statics: Vec<Rc<FuncDef>>,
    /// Methods that are not public, with their `Access`.
    pub method_access: Vec<(String, Visibility)>,
    /// The members of an `enumeration` block, with their constructor arguments.
    pub enums: Vec<(String, Vec<Expr>)>,
    /// Static methods declared by signature, defined in their own files (`@Name` folder).
    pub declared_static: Vec<String>,
    /// The names in `events` blocks.
    pub events: Vec<String>,
    /// `classdef (Abstract) Name`: no objects of it, only of subclasses.
    pub abstract_class: bool,
    /// Methods declared in a `methods (Abstract)` block: a subclass must define them.
    pub abstract_methods: Vec<String>,
    /// `classdef (Sealed) Name`: no class may derive from it.
    pub sealed: bool,
    /// Methods in a `methods (Sealed)` block: a subclass may not redefine them.
    pub sealed_methods: Vec<String>,
}

/// Who may get or set a property, or call a method.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Visibility {
    #[default]
    Public,
    /// The class and its subclasses.
    Protected,
    /// The class itself.
    Private,
    /// Set only in a constructor (`SetAccess = immutable`).
    Immutable,
}

/// One property: its name, default value, attributes and validation.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PropDef {
    pub name: String,
    pub default: Option<Expr>,
    pub constant: bool,
    /// No stored value: its `get.` method computes it.
    pub dependent: bool,
    pub get_access: Visibility,
    pub set_access: Visibility,
    /// `(1,3)`: each size, None for `:`.
    pub size: Option<Vec<Option<usize>>>,
    /// `double`, `char`, a class name …
    pub class: Option<String>,
    /// `{mustBePositive, mustBeLessThan(x, 10)}`
    pub validators: Vec<Expr>,
    /// `SetObservable`: setting it fires `PreSet` and `PostSet` (handle classes).
    pub set_observable: bool,
    /// `GetObservable`: reading it fires `PreGet` and `PostGet` (handle classes).
    pub get_observable: bool,
    /// `Hidden`: not listed by `properties`, `fieldnames` or the display, but usable.
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    Expr(Expr),
    Assign(Vec<LValue>, Expr),
    /// Octave's `x(i) += e` (also `-= *= /= ^=`, `x++`, `x--`): the target and the value
    /// `x(i) + (e)` it gets. Like `Assign`, except that the target's subscripts are
    /// evaluated once.
    OpAssign(LValue, Expr),
    If(Vec<(Expr, Vec<Stmt>)>, Option<Vec<Stmt>>),
    For(String, Expr, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    /// `do, body, until cond`: the body runs at least once.
    DoUntil(Vec<Stmt>, Expr),
    /// `unwind_protect, body, unwind_protect_cleanup, cleanup, end_unwind_protect`: the
    /// cleanup runs however the body ends (normally, by error, break or return).
    Unwind(Vec<Stmt>, Vec<Stmt>),
    /// `switch value, case a, …, otherwise, …, end`
    Switch(Expr, Vec<(Expr, Vec<Stmt>)>, Option<Vec<Stmt>>),
    /// `try, body, catch err, handler, end`
    Try(Vec<Stmt>, Option<String>, Vec<Stmt>),
    Break,
    Continue,
    Return,
    Function(Rc<FuncDef>),
    Classdef(Rc<ClassDef>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub line: usize,
    /// `false` when the statement ends with `;`.
    pub print: bool,
}
