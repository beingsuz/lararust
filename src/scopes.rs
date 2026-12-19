use crate::naming::{ident, rust_string};
use crate::probe::Model;

const SOFT_DELETES: &str = "Illuminate\\Database\\Eloquent\\SoftDeletes";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scope {
    pub deleted_at: Option<String>,
    pub wheres: Vec<(String, String)>,
}

impl Scope {
    pub fn soft_deletes(&self) -> bool {
        self.deleted_at.is_some()
    }

    pub fn code(&self, name: &str) -> String {
        let column = |c: &str| format!("Self::{}", field(c));
        let wheres: Vec<String> = self.wheres.iter().map(|(c, v)| format!("{}.eq({})", column(c), rust_string(v))).collect();
        let mut all = wheres.clone();
        if let Some(deleted) = &self.deleted_at {
            all.insert(0, format!("{}.is_null()", column(deleted)));
        }
        let mut code = format!(
            "impl {name} {{\n    pub fn default_scope() -> laravel::db::Condition {{\n        {}\n    }}\n\n    pub fn scoped() -> laravel::db::Builder<Self> {{\n        Self::query().filter(Self::default_scope())\n    }}\n",
            all.join(" & ")
        );
        if let Some(deleted) = &self.deleted_at {
            let unscoped = wheres.iter().fold("Self::query()".to_owned(), |q, w| format!("{q}.filter({w})"));
            let field = field(deleted);
            code.push_str(&format!(
                "\n    pub fn with_trashed() -> laravel::db::Builder<Self> {{\n        {unscoped}\n    }}\n\n    pub fn only_trashed() -> laravel::db::Builder<Self> {{\n        Self::with_trashed().filter(Self::{field}.is_not_null())\n    }}\n\n    pub fn trashed(&self) -> bool {{\n        self.{field}.is_some()\n    }}\n\n    pub async fn soft_delete(&mut self) -> laravel::Result<()> {{\n        let {field} = Some(laravel::now().timestamp());\n        laravel::model::update!(self {{ {field} }}).await?;\n        Ok(())\n    }}\n\n    pub async fn restore(&mut self) -> laravel::Result<()> {{\n        let {field}: Option<laravel::time::Timestamp> = None;\n        laravel::model::update!(self {{ {field} }}).await?;\n        Ok(())\n    }}\n"
            ));
        }
        code.push_str("}\n");
        code
    }
}

pub fn field(column: &str) -> String {
    let field = ident(column);
    if field.starts_with("r#") || ["query", "find", "create", "update", "delete"].contains(&field.as_str()) {
        format!("{column}_column")
    } else {
        field
    }
}

pub fn of(model: &Model) -> Result<Option<Scope>, String> {
    let code = model.source.as_ref().map_or("", |s| s.code.as_str());
    let mut scope = Scope::default();
    if model.traits.iter().any(|t| t == SOFT_DELETES) {
        let custom = regex::Regex::new(r#"const\s+DELETED_AT\s*=\s*'([^']+)'"#).expect("valid regex");
        scope.deleted_at = Some(custom.captures(code).map_or("deleted_at".to_owned(), |c| c[1].to_owned()));
    }
    if code.contains("addGlobalScope") {
        return Err(format!("{}: addGlobalScope isn't translated; its queries miss that scope", model.short));
    }
    if code.contains("function newQuery") {
        let body = regex::Regex::new(r"function newQuery\s*\([^)]*\)\s*\{\s*return\s+parent::newQuery\([^)]*\)((?:\s*->\s*where\(\s*'[^']+'\s*,\s*'[^']*'\s*\))+)\s*;\s*\}")
            .expect("valid regex");
        let Some(found) = body.captures(code) else {
            return Err(format!("{}: newQuery() override isn't a chain of where(column, value); its queries miss that scope", model.short));
        };
        let pair = regex::Regex::new(r"where\(\s*'([^']+)'\s*,\s*'([^']*)'\s*\)").expect("valid regex");
        scope.wheres = pair.captures_iter(&found[1]).map(|c| (c[1].to_owned(), c[2].to_owned())).collect();
    }
    Ok((scope != Scope::default()).then_some(scope))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::Source;

    fn model(traits: &[&str], code: &str) -> Model {
        Model {
            short: "Gateway".into(),
            traits: traits.iter().map(|t| (*t).to_owned()).collect(),
            source: Some(Source { code: code.into(), ..Default::default() }),
            ..Default::default()
        }
    }

    #[test]
    fn reads_soft_deletes_and_new_query_wheres() {
        let scope = of(&model(&[SOFT_DELETES], "public function newQuery($excludeDeleted = true)\n{\n    return parent::newQuery($excludeDeleted)->where('type', 'gateway');\n}")).unwrap().unwrap();
        assert_eq!(scope.deleted_at.as_deref(), Some("deleted_at"));
        assert_eq!(scope.wheres, vec![("type".to_owned(), "gateway".to_owned())]);
        let code = scope.code("Gateway");
        assert!(code.contains("Self::deleted_at.is_null() & Self::type_column.eq(\"gateway\")"));
        assert!(code.contains("Self::query().filter(Self::type_column.eq(\"gateway\"))"));
    }

    #[test]
    fn plain_models_have_no_scope() {
        assert_eq!(of(&model(&[], "class User {}")).unwrap(), None);
        assert!(of(&model(&[], "public function newQuery() { return parent::newQuery()->orderBy('x'); }")).is_err());
    }
}
