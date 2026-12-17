#[derive(Clone)]
pub enum Expr {
    Lit(String),
    Cb(&'static str),
    Static(&'static str, &'static str, Vec<Expr>),
    Func(&'static str, Vec<Expr>),
    Call(Box<Expr>, &'static str, Vec<Expr>),
    Prop(Box<Expr>, &'static str),
    Let(&'static str, Box<Expr>, Box<Expr>),
    Var(&'static str),
    ByRef(&'static str, &'static str, Box<Expr>, Vec<Expr>),
}

pub struct Case {
    pub name: String,
    pub expr: Expr,
}

pub fn case(name: &str, expr: Expr) -> Case {
    Case { name: name.to_owned(), expr }
}

pub fn j(json: &str) -> Expr {
    Expr::Lit(json.to_owned())
}

pub fn s(text: &str) -> Expr {
    Expr::Lit(serde_json::to_string(text).expect("string json"))
}

pub fn n(value: i64) -> Expr {
    Expr::Lit(value.to_string())
}

pub fn f(value: f64) -> Expr {
    Expr::Lit(format!("{value:?}"))
}

pub fn b(value: bool) -> Expr {
    Expr::Lit(value.to_string())
}

pub fn null() -> Expr {
    Expr::Lit("null".to_owned())
}

pub fn cb(name: &'static str) -> Expr {
    Expr::Cb(name)
}

pub fn st<const N: usize>(class: &'static str, method: &'static str, args: [Expr; N]) -> Expr {
    Expr::Static(class, method, args.into())
}

pub fn func<const N: usize>(name: &'static str, args: [Expr; N]) -> Expr {
    Expr::Func(name, args.into())
}

pub fn col(json: &str) -> Expr {
    Expr::Func("collect", vec![j(json)])
}

pub fn var(name: &'static str) -> Expr {
    Expr::Var(name)
}

pub fn bind(name: &'static str, value: Expr, then: Expr) -> Expr {
    Expr::Let(name, Box::new(value), Box::new(then))
}

impl Expr {
    pub fn m<const N: usize>(self, method: &'static str, args: [Expr; N]) -> Expr {
        Expr::Call(Box::new(self), method, args.into())
    }

    pub fn m0(self, method: &'static str) -> Expr {
        Expr::Call(Box::new(self), method, Vec::new())
    }

    pub fn p(self, name: &'static str) -> Expr {
        Expr::Prop(Box::new(self), name)
    }

    pub fn arr(self) -> Expr {
        self.m0("toArray")
    }
}

pub fn php_class(short: &str) -> &'static str {
    match short {
        "Str" => "Illuminate\\Support\\Str",
        "Arr" => "Illuminate\\Support\\Arr",
        "Collection" => "Illuminate\\Support\\Collection",
        "Number" => "Illuminate\\Support\\Number",
        "Carbon" => "Carbon\\Carbon",
        _ => "Illuminate\\Support\\Str",
    }
}

pub fn by_ref<const N: usize>(class: &'static str, method: &'static str, target: Expr, rest: [Expr; N]) -> Expr {
    Expr::ByRef(class, method, Box::new(target), rest.into())
}
