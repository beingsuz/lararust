use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::super::lower::{Gap, Signature, indent};
use super::super::schema::Schema;
use super::super::ty::Ty;
use super::ast::{Class, Expr};
use super::listeners::lower_body;
use super::passes::prepare;
use super::{Inventory, Item};
use crate::naming::{ident, snake};

pub(super) fn job_options(class: &Class) -> String {
    let mut options = Vec::new();
    for (prop, _, default) in &class.props {
        match (prop.as_str(), default) {
            ("tries", Some(Expr::Int(n))) => options.push(format!("tries = {n}")),
            ("timeout", Some(Expr::Int(n))) => options.push(format!("timeout = {n}.seconds()")),
            _ => {}
        }
    }
    if options.is_empty() { String::new() } else { format!("({})", options.join(", ")) }
}

pub(super) fn jobs(schema: &Schema, inv: &Inventory, signatures: &BTreeMap<String, Signature>) -> Vec<Item> {
    let mut jobs = Vec::new();
    for job in &inv.jobs {
        let class = &job.class;
        let handle = class.methods.iter().find(|m| m.name == "handle");
        let mut item = Item {
            unit: job.key.clone(),
            method: "handle".into(),
            dir: "app/Jobs",
            php_lines: job.lines,
            file: snake(&job.group),
            code: Err(Gap::Unsupported("not lowered".into())),
            sends: Vec::new(),
            parts: Vec::new(),
        };
        item.code = (|| {
            if let Some(f) = job.fields.iter().find(|f| f.ty.is_err()) {
                return Err(Gap::Untyped(f.ty.clone().err().unwrap_or_default()));
            }
            let handle = handle.ok_or_else(|| Gap::Unsupported("job without handle()".into()))?;
            let info = schema.model(&job.key).cloned().ok_or_else(|| Gap::Unbound(job.key.clone()))?;
            let mut info = info;
            info.aliases = super::super::classes::aliases(class, schema);
            let prepared = prepare(&handle.body, class, inv, None)?;
            item.sends = prepared.sends.clone();
            let lowering = lower_body(schema, &info, signatures, &prepared.body, &[], true)?;
            let (lines, uses) = (lowering.lines, lowering.uses);
            let options = job_options(class);
            let mut code = String::from("#[derive(laravel::queue::Queueable)]\n");
            let _ = writeln!(code, "pub struct {} {{", job.key);
            for f in &job.fields {
                let ty = f.ty.clone().expect("typed");
                let _ = writeln!(code, "    pub {}: {ty},", ident(&snake(&f.php)));
            }
            let _ = write!(
                code,
                "}}\n\n#[laravel::queue::job{options}]\nimpl {} {{\n    async fn handle(self) -> laravel::Result<()> {{\n",
                job.key
            );
            for line in &lines {
                code.push_str(&indent(line, 2));
                code.push('\n');
            }
            code.push_str("        Ok(())\n    }\n}");
            let mut uses = uses;
            for f in &job.fields {
                if let Ok(Ty::Model(m)) = &f.ty {
                    uses.insert(schema.path(m));
                }
            }
            Ok((code, uses))
        })();
        jobs.push(item);
    }
    jobs
}
