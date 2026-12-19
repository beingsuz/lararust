//! lararust: port a Laravel PHP app to Laravel for Rust, route by route, checked against the
//! original's recorded behavior.

mod analyze;
mod cases;
mod codegen;
mod app_gate;
mod compile_app;
mod db;
mod engine;
mod ext;
mod ext_gate;
mod ext_install;
mod ext_shadow;
mod ext_scenario;
mod gate;
mod migrations;
mod models_gen;
mod morphs;
mod naming;
mod native;
mod php;
mod php_time;
mod phpx;
mod phpx_diff;
mod port;
mod probe;
mod reach;
mod record;
mod rules;
mod scopes;
mod state;

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

use crate::probe::Probe;
use crate::record::{Recording, Workspace};
use crate::state::{State, Status};

#[derive(Parser)]
#[command(
    version,
    about = "Port a Laravel PHP app to Laravel for Rust, checked against the original's recorded behavior."
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Inspect a Laravel PHP app and write a port plan (PLAN.md and plan.json).
    Analyze {
        php_app: PathBuf,
        #[arg(long, default_value = "lararust-plan")]
        out: PathBuf,
    },
    /// Generate a Laravel for Rust app: migrations, models, inputs, routes, and forwarding handler stubs.
    Scaffold {
        php_app: PathBuf,
        rust_app: PathBuf,
        /// A laravel/rust skeleton checkout (cloned from GitHub when omitted).
        #[arg(long)]
        skeleton: Option<PathBuf>,
    },
    /// Run the PHP app on a freshly seeded SQLite database and record how it answers each request.
    Record {
        rust_app: PathBuf,
        /// Extra requests as JSON: [{"name", "method", "path", "headers", "body"}].
        #[arg(long)]
        cases: Option<PathBuf>,
        #[arg(long, help = "SQL applied to the seeded database before recording, such as API keys and rows the cases read")]
        fixtures: Option<PathBuf>,
    },
    /// Replay the recordings against the Rust app (which forwards unported routes to PHP) and compare.
    Gate {
        rust_app: PathBuf,
        /// Only this route (`GET api/posts/{post}`) or handler (`posts::show`).
        #[arg(long)]
        unit: Option<String>,
        #[arg(long, short)]
        verbose: bool,
    },
    /// Port pending routes with an AI agent, looping until the gate passes.
    Port {
        rust_app: PathBuf,
        /// The route or handler to port; the next pending one when omitted.
        #[arg(long)]
        unit: Option<String>,
        /// Port every pending route.
        #[arg(long)]
        all: bool,
        /// The agent command; the prompt is appended as its last argument unless it contains {prompt} or {prompt_file}.
        #[arg(long, default_value = "claude -p --dangerously-skip-permissions")]
        agent: String,
        #[arg(long, default_value_t = 5)]
        rounds: u32,
        /// Print the prompt instead of running the agent.
        #[arg(long)]
        dry_run: bool,
    },
    /// Show each route and whether it is pending, ported, or passing.
    Status { rust_app: PathBuf },
    /// Add a rule every future agent prompt includes, or list them.
    Rules {
        rust_app: PathBuf,
        rule: Option<String>,
    },
    /// Stop the gate comparing a response value (a JSON path such as `$.message`), or list those paths.
    Ignore {
        rust_app: PathBuf,
        path: Option<String>,
        /// Only for responses with this status.
        #[arg(long)]
        status: Option<u16>,
    },
    /// Serve the Rust app in front of the PHP app: ported routes run in Rust, the rest go to PHP.
    Serve {
        rust_app: PathBuf,
        #[arg(long, default_value_t = 8000)]
        port: u16,
        /// The PHP app's URL; started on a free port with the recorded database when omitted.
        #[arg(long)]
        php_url: Option<String>,
    },
    /// Check that PHP, Composer, and Cargo are available.
    Doctor,
    #[command(about = "Translate one PHP file to Rust over php-rt and print it")]
    Translate { file: PathBuf },
    #[command(about = "Compile a whole Laravel app (app + traced vendor code) into a Rust binary")]
    CompileApp {
        php_app: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long = "uri", default_values_t = vec!["/".to_owned()])]
        uris: Vec<String>,
        #[arg(long, default_value = "crates")]
        runtime_crates: PathBuf,
        #[arg(long)]
        build: bool,
    },
    #[command(about = "Emit typed Rust for the custom methods of the PHP app's models into a scaffolded app")]
    NativeModels { php_app: PathBuf, rust_app: PathBuf },
    #[command(about = "Emit typed handlers for the PHP app's JSON API routes, with the models they need")]
    NativeApi { php_app: PathBuf, rust_app: PathBuf },
    #[command(about = "Run emitted pure model methods and their PHP originals on the same inputs and compare")]
    NativeDiff {
        php_app: PathBuf,
        rust_app: PathBuf,
        #[arg(long)]
        cases: PathBuf,
    },
    #[command(about = "Replay recorded extension scenarios against the emitted extensions and their PHP originals")]
    NativeExtCheck {
        php_app: PathBuf,
        rust_app: PathBuf,
        #[arg(long, default_value = "scenarios")]
        scenarios: PathBuf,
    },
    #[command(about = "Convert the PHP app's Blade templates into Jinja views with typed contexts")]
    NativeViews { php_app: PathBuf, rust_app: PathBuf },
    #[command(about = "Run the native generators in order: models, API, views and Livewire")]
    Native {
        php_app: PathBuf,
        rust_app: PathBuf,
        #[arg(long)]
        expect: Option<PathBuf>,
        #[arg(long)]
        write_expect: Option<PathBuf>,
    },
    #[command(about = "Generate typed Livewire components, their views and page routes from the PHP app's components")]
    NativeLivewire { php_app: PathBuf, rust_app: PathBuf },
    #[command(about = "Render converted views in PHP and in the generated app with the same fixtures and compare")]
    NativeViewsCheck {
        php_app: PathBuf,
        rust_app: PathBuf,
        #[arg(long)]
        cases: PathBuf,
    },
    #[command(about = "Compare a compiled app's responses with the PHP app's for the same URIs")]
    AppGate {
        php_app: PathBuf,
        #[arg(long, default_value = "http://127.0.0.1:8080")]
        base: String,
        #[arg(long = "uri")]
        uris: Vec<String>,
        #[arg(long)]
        uris_file: Option<PathBuf>,
    },
    #[command(about = "Translate every PHP file under a project and report coverage")]
    TranslateDir {
        root: PathBuf,
        #[arg(long, num_args = 1.., default_values_t = vec!["app".to_owned(), "extensions".to_owned()])]
        include: Vec<String>,
    },
    #[command(about = "Convert a Paymenter extension folder into a Rust crate")]
    Ext {
        dir: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "crates")]
        runtime_crates: PathBuf,
    },
    #[command(about = "Report which functions and methods are reachable from application code")]
    Reach { php_app: PathBuf },
    #[command(about = "Run PHP test classes in PHP and translated to Rust, and compare")]
    PhpxDiff {
        dir: PathBuf,
        #[arg(long, default_value = "crates")]
        runtime_crates: PathBuf,
    },
    #[command(about = "Install an uploaded extension zip: PHP original, Rust conversion, gate")]
    ExtInstall {
        zip: PathBuf,
        #[arg(long)]
        php_app: PathBuf,
        #[arg(long)]
        rust_app: PathBuf,
        #[arg(long, default_value = "crates")]
        runtime_crates: PathBuf,
    },
    #[command(about = "Replay recorded production calls of a PHP extension against its Rust conversion")]
    ExtShadow {
        crate_dir: PathBuf,
        #[arg(long)]
        php_app: PathBuf,
        #[arg(long)]
        recordings: Option<PathBuf>,
        #[arg(long)]
        promote_after: Option<usize>,
        #[arg(long)]
        rust_app: Option<PathBuf>,
        #[arg(long, default_value = "crates")]
        runtime_crates: PathBuf,
    },
    #[command(about = "Install the shadow recorder into a Paymenter app and choose the extensions it records")]
    ExtShadowInstall {
        #[arg(long)]
        php_app: PathBuf,
        #[arg(long)]
        extension: Vec<String>,
        #[arg(long)]
        uninstall: bool,
    },
    #[command(about = "Run a converted extension against the PHP original on a scenario")]
    ExtGate {
        crate_dir: PathBuf,
        #[arg(long)]
        php_app: PathBuf,
        #[arg(long)]
        scenario: PathBuf,
        #[arg(long, default_value = "crates")]
        runtime_crates: PathBuf,
    },
}

fn main() {
    if let Err(error) = run(Cli::parse()) {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Cmd::Analyze { php_app, out } => {
            let php_app = existing(&php_app)?;
            let probe = Probe::run(
                &php_app,
                &std::env::temp_dir()
                    .join(format!("lararust-analyze-{}.sqlite", std::process::id())),
            )?;
            let plan = analyze::plan(&php_app, &probe)?;
            std::fs::create_dir_all(&out)?;
            std::fs::write(out.join("plan.json"), serde_json::to_string_pretty(&plan)?)?;
            std::fs::write(
                out.join("probe.json"),
                serde_json::to_string_pretty(&probe)?,
            )?;
            let md = analyze::markdown(&plan, &php_app);
            std::fs::write(out.join("PLAN.md"), &md)?;
            print!("{md}");
            println!(
                "\nWrote {}/PLAN.md, plan.json and probe.json",
                out.display()
            );
        }
        Cmd::Scaffold {
            php_app,
            rust_app,
            skeleton,
        } => {
            let php_app = existing(&php_app)?;
            let skeleton = match skeleton {
                Some(path) => existing(&path)?,
                None => fetch_skeleton()?,
            };
            let probe = Probe::run(
                &php_app,
                &std::env::temp_dir()
                    .join(format!("lararust-scaffold-{}.sqlite", std::process::id())),
            )?;
            let report = codegen::scaffold(&php_app, &rust_app, &skeleton, &probe)?;
            println!(
                "Generated {} files in {}",
                report.files.len(),
                rust_app.display()
            );
            if !report.notes.is_empty() {
                println!("\nNeeds attention:");
                for note in &report.notes {
                    println!("  - {note}");
                }
            }
            println!("\n{}", codegen::PROXY_NOTE);
            println!(
                "\nNext: lararust record {0} && lararust gate {0}",
                rust_app.display()
            );
        }
        Cmd::Record { rust_app, cases, fixtures } => record(&rust_app, cases.as_deref(), fixtures.as_deref())?,
        Cmd::Gate {
            rust_app,
            unit,
            verbose,
        } => {
            let report = gate::run(&rust_app, unit.as_deref())?;
            for result in &report.results {
                let mark = if result.passed { "PASS" } else { "FAIL" };
                let via = if result.native { "rust" } else { "php " };
                println!("{mark} [{via}] {}", result.name);
                if !result.passed || verbose {
                    for difference in &result.differences {
                        println!("       {difference}");
                    }
                }
            }
            let failed = report.failures().count();
            let native = report.results.iter().filter(|r| r.native).count();
            println!(
                "\n{} of {} recordings match ({} handled natively by Rust, {} forwarded to PHP)",
                report.results.len() - failed,
                report.results.len(),
                native,
                report.results.len() - native
            );
            if failed > 0 {
                bail!("{failed} recordings differ");
            }
        }
        Cmd::Port {
            rust_app,
            unit,
            all,
            agent,
            rounds,
            dry_run,
        } => {
            port::run(
                &rust_app,
                &port::Options {
                    agent,
                    rounds,
                    unit,
                    all,
                    dry_run,
                },
            )?;
        }
        Cmd::Status { rust_app } => {
            let state = State::load(&rust_app)?;
            let native = gate::native_units(&rust_app, &state);
            for unit in &state.units {
                let status = match (unit.status, native.get(&unit.key).copied().unwrap_or(false)) {
                    (Status::Passing, _) => "passing",
                    (_, true) => "ported (not gated)",
                    _ => "pending (forwarded to PHP)",
                };
                println!("{status:<28} {:<40} {}", unit.key, unit.handler);
            }
            let passing = state
                .units
                .iter()
                .filter(|u| u.status == Status::Passing)
                .count();
            println!(
                "\n{passing}/{} routes ported and passing",
                state.units.len()
            );
        }
        Cmd::Rules { rust_app, rule } => {
            let mut state = State::load(&rust_app)?;
            if let Some(rule) = rule {
                state.rules.push(rule);
                state.save(&rust_app)?;
            }
            for (i, rule) in state.rules.iter().enumerate() {
                println!("{}. {rule}", i + 1);
            }
        }
        Cmd::Ignore {
            rust_app,
            path,
            status,
        } => {
            let mut state = State::load(&rust_app)?;
            if let Some(path) = path {
                state.ignore.push(state::Ignore { path, status });
                state.save(&rust_app)?;
            }
            for rule in &state.ignore {
                match rule.status {
                    Some(status) => println!("{} (status {status})", rule.path),
                    None => println!("{}", rule.path),
                }
            }
        }
        Cmd::Serve {
            rust_app,
            port,
            php_url,
        } => serve(&rust_app, port, php_url)?,
        Cmd::Doctor => doctor()?,
        Cmd::AppGate { php_app, base, mut uris, uris_file } => {
            if let Some(file) = uris_file {
                uris.extend(std::fs::read_to_string(file)?.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_owned));
            }
            if uris.is_empty() {
                uris.push("/".to_owned());
            }
            let outcome = app_gate::run(&php_app.canonicalize()?, &base, &uris)?;
            if outcome.matched != outcome.total {
                anyhow::bail!("{} responses differ", outcome.total - outcome.matched);
            }
        }
        Cmd::CompileApp { php_app, out, uris, runtime_crates, build } => {
            let built = compile_app::run(&php_app, &out, &uris, &runtime_crates)?;
            println!(
                "{} files in {} packages translated into {} ({} unsupported constructs)",
                built.files,
                built.packages,
                out.display(),
                built.unsupported
            );
            if build {
                compile_app::build(&out)?;
            }
        }
        Cmd::TranslateDir { root, include } => {
            let files: Vec<PathBuf> = include
                .iter()
                .flat_map(|dir| walkdir::WalkDir::new(root.join(dir)).into_iter().filter_map(|e| e.ok()))
                .map(|e| e.into_path())
                .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "php") && !p.to_string_lossy().ends_with(".blade.php"))
                .collect();
            let mut traits = phpx::Traits::new();
            for file in &files {
                phpx::collect_traits(&String::from_utf8_lossy(&std::fs::read(file).unwrap_or_default()), &mut traits);
            }
            let mut clean = 0;
            let mut constructs = std::collections::BTreeMap::<String, usize>::new();
            for file in &files {
                let source = String::from_utf8_lossy(&std::fs::read(file)?).into_owned();
                let relative = file.strip_prefix(&root).unwrap_or(file).display().to_string();
                let options = phpx::Options { host: "__host".into(), file_id: relative.clone(), traits: traits.clone(), runtime_requires: false, ref_methods: Default::default() };
                let translated = phpx::translate(&source, &options);
                if translated.unsupported.is_empty() {
                    clean += 1;
                }
                for item in &translated.unsupported {
                    let kind = item.splitn(3, ": ").nth(1).unwrap_or(item).to_owned();
                    *constructs.entry(kind).or_default() += 1;
                    eprintln!("{relative}: {item}");
                }
            }
            println!("{} files, {clean} clean, {} with gaps", files.len(), files.len() - clean);
            for (kind, count) in constructs {
                println!("  {count:4} {kind}");
            }
        }
        Cmd::Translate { file } => {
            let source = std::fs::read_to_string(&file)?;
            let translated = phpx::translate(&source, &phpx::Options::default());
            for class in &translated.classes {
                println!("{}", class.rust);
            }
            for item in &translated.unsupported {
                eprintln!("unsupported: {item}");
            }
        }
        Cmd::NativeModels { php_app, rust_app } => {
            native::print(&native::run(&existing(&php_app)?, &existing(&rust_app)?)?)
        }
        Cmd::NativeApi { php_app, rust_app } => {
            native::http::print(&native::http::run(&existing(&php_app)?, &existing(&rust_app)?)?)
        }
        Cmd::NativeDiff { php_app, rust_app, cases } => {
            native::diff::print(&native::diff::run(&existing(&php_app)?, &existing(&rust_app)?, &cases)?)
        }
        Cmd::NativeExtCheck { php_app, rust_app, scenarios } => {
            native::ext_check::print(&native::ext_check::run(&existing(&php_app)?, &existing(&rust_app)?, &scenarios)?)
        }
        Cmd::Native { php_app, rust_app, expect, write_expect } => {
            let (php_app, rust_app) = (existing(&php_app)?, existing(&rust_app)?);
            let mut manifest = native::expect::Collector::default();
            println!("== models");
            let models = native::run(&php_app, &rust_app)?;
            native::print(&models);
            manifest.models(&models);
            println!("\n== api");
            let api = native::http::run(&php_app, &rust_app)?;
            native::http::print(&api);
            manifest.api(&api);
            println!("\n== views");
            let views = native::views::run(&php_app, &rust_app)?;
            native::views::print(&views);
            manifest.views(&views);
            println!("\n== livewire");
            let livewire = native::livewire::run(&php_app, &rust_app)?;
            native::livewire::print(&livewire);
            manifest.livewire(&livewire);
            println!("\n== filament");
            let filament = native::filament::run(&php_app, &rust_app)?;
            native::filament::print(&filament);
            manifest.filament(&filament);
            println!("\n== session");
            native::session::print(&native::session::run(&php_app, &rust_app)?);
            println!("\n{}", codegen::PROXY_NOTE);
            native::expect::check(&manifest, expect.as_deref(), write_expect.as_deref())?;
        }
        Cmd::NativeLivewire { php_app, rust_app } => {
            native::livewire::print(&native::livewire::run(&existing(&php_app)?, &existing(&rust_app)?)?)
        }
        Cmd::NativeViews { php_app, rust_app } => {
            native::views::print(&native::views::run(&existing(&php_app)?, &existing(&rust_app)?)?)
        }
        Cmd::NativeViewsCheck { php_app, rust_app, cases } => {
            native::views::check::print(&native::views::check::run(&existing(&php_app)?, &existing(&rust_app)?, &cases)?)
        }
        Cmd::Reach { php_app } => reach::print(&reach::run(&php_app)?),
        Cmd::PhpxDiff { dir, runtime_crates } => {
            let (_, failed) = phpx_diff::run(&dir, &runtime_crates)?;
            if failed > 0 {
                bail!("{failed} cases differ");
            }
        }
        Cmd::ExtInstall { zip, php_app, rust_app, runtime_crates } => {
            let installed = ext_install::install(&zip, &existing(&php_app)?, &existing(&rust_app)?, &runtime_crates)?;
            println!(
                "{} ({}) runs in {}: {}",
                installed.name,
                installed.status.kind,
                installed.status.runs,
                installed.status.gate.unwrap_or_default()
            );
        }
        Cmd::ExtShadow { crate_dir, php_app, recordings, promote_after, rust_app, runtime_crates } => {
            let php_app = existing(&php_app)?;
            let recordings = recordings.unwrap_or_else(|| ext_shadow::recordings_dir(&php_app));
            let report = ext_shadow::replay(&php_app, &crate_dir, &recordings, &runtime_crates)?;
            if let Some(after) = promote_after {
                let rust_app = match rust_app {
                    Some(path) => existing(&path)?,
                    None => crate_dir
                        .ancestors()
                        .nth(3)
                        .filter(|p| p.join(".lararust").exists())
                        .map(Path::to_path_buf)
                        .context("pass --rust-app: the crate is not inside a Rust app's extensions folder")?,
                };
                ext_shadow::promote(&php_app, &rust_app, &runtime_crates, &report, after)?;
            }
            let failed = report.count(ext_shadow::Status::Fail);
            if failed > 0 {
                bail!("{failed} recorded calls differ");
            }
        }
        Cmd::ExtShadowInstall { php_app, extension, uninstall } => {
            let php_app = existing(&php_app)?;
            if uninstall {
                ext_shadow::uninstall(&php_app)?;
                println!("Removed the shadow recorder from {}", php_app.display());
            } else {
                ext_shadow::install(&php_app, &extension)?;
                println!("Shadow recorder installed in {}; recordings go to {}", php_app.display(), ext_shadow::recordings_dir(&php_app).display());
            }
        }
        Cmd::ExtGate { crate_dir, php_app, scenario, runtime_crates } => {
            let outcome = ext_gate::run(&existing(&php_app)?, &crate_dir, &scenario, &runtime_crates)?;
            if outcome.failed > 0 {
                bail!("{} calls differ", outcome.failed);
            }
        }
        Cmd::Ext { dir, out, runtime_crates } => {
            let report = ext::convert(&dir, &out, &runtime_crates)?;
            println!(
                "{} {} -> {} ({} classes, {} unsupported)",
                report.kind,
                report.extension,
                out.display(),
                report.classes.len(),
                report.unsupported.len()
            );
            for item in &report.unsupported {
                println!("  unsupported: {item}");
            }
        }
    }
    Ok(())
}

fn existing(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .with_context(|| format!("{} doesn't exist", path.display()))
}

fn fetch_skeleton() -> Result<PathBuf> {
    let path = codegen::default_skeleton();
    if !path.join("Cargo.toml").exists() {
        println!("Cloning the laravel/rust skeleton into {}", path.display());
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        let status = Command::new("git")
            .args(["clone", "--depth", "1", "https://github.com/laravel/rust"])
            .arg(&path)
            .status()?;
        if !status.success() {
            bail!("cloning laravel/rust failed; pass --skeleton");
        }
    }
    Ok(path)
}

fn record(rust_app: &Path, extra: Option<&Path>, fixtures: Option<&Path>) -> Result<()> {
    let state = State::load(rust_app)?;
    let workspace = Workspace::new(rust_app)?;
    println!(
        "Migrating and seeding a fresh database for {}",
        state.php_app.display()
    );
    let probe = Probe::run(&state.php_app, &workspace.seed())?;
    std::fs::write(workspace.probe(), serde_json::to_string_pretty(&probe)?)?;
    if let Some(fixtures) = fixtures {
        let sql = std::fs::read_to_string(fixtures).with_context(|| format!("reading {}", fixtures.display()))?;
        let dialect = native::dialect::Dialect::of(engine::selected().map(|server| server.connection.as_str()));
        db::apply_sql(&workspace.seed(), &dialect.rewrite(&sql)).context("applying fixtures")?;
    }
    let mut cases = cases::generate(&probe, &workspace.seed());
    let default_cases = state.php_app.join("lararust.cases.json");
    for file in extra
        .map(Path::to_owned)
        .into_iter()
        .chain(default_cases.exists().then_some(default_cases))
    {
        cases.extend(cases::from_file(&file, &probe)?);
    }
    let database = workspace.database();
    db::restore(&workspace.seed(), &database)?;
    let server = php::serve(&state.php_app, &database, php::free_port()?)?;
    let mut recordings = Vec::new();
    for case in cases {
        let expected = record::run(&server.url, &case.request, &workspace.seed(), &database)?;
        println!(
            "{} {:<40} {}",
            expected.status,
            case.name,
            if expected.db.is_empty() {
                String::new()
            } else {
                format!(
                    "(writes {})",
                    expected.db.keys().cloned().collect::<Vec<_>>().join(", ")
                )
            }
        );
        recordings.push(Recording { case, expected });
    }
    std::fs::write(
        workspace.recordings(),
        serde_json::to_string_pretty(&recordings)?,
    )?;
    println!(
        "\nRecorded {} requests in {}",
        recordings.len(),
        workspace.recordings().display()
    );
    Ok(())
}

fn serve(rust_app: &Path, port: u16, php_url: Option<String>) -> Result<()> {
    let state = State::load(rust_app)?;
    let workspace = Workspace::new(rust_app)?;
    let output = gate::build(rust_app)?;
    if !output.status.success() {
        bail!(
            "cargo build failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let mut _php = None;
    let mut php_path = None;
    let php_url = match php_url {
        Some(url) => url,
        None => {
            php_path = Some(state.php_app.clone());
            if !db::exists(&workspace.database()) {
                db::restore(&workspace.seed(), &workspace.database())?;
            }
            let server = php::serve(&state.php_app, &workspace.database(), php::free_port()?)?;
            let url = server.url.clone();
            _php = Some(server);
            url
        }
    };
    println!("PHP app: {php_url}\nRust front door: http://127.0.0.1:{port} (Ctrl-C to stop)");
    let status = Command::new(gate::binary(rust_app)?)
        .current_dir(rust_app)
        .arg("serve")
        .env("SERVER_PORT", port.to_string())
        .env("DB_CONNECTION", db::connection_name())
        .env("DATABASE_URL", db::rust_url(&workspace.database()))
        .env("LARAVEL_PHP_URL", &php_url)
        .envs(php_path.iter().map(|path| ("LARAVEL_PHP_PATH", path)))
        .status()?;
    if !status.success() {
        bail!("the Rust app exited with {status}");
    }
    Ok(())
}

fn doctor() -> Result<()> {
    let mut ok = true;
    for (name, args) in [
        (php::php_binary(), vec!["-v"]),
        ("composer".into(), vec!["-V"]),
        ("cargo".into(), vec!["-V"]),
        ("git".into(), vec!["--version"]),
    ] {
        match Command::new(&name).args(&args).output() {
            Ok(output) if output.status.success() => {
                println!(
                    "ok   {name}: {}",
                    String::from_utf8_lossy(&output.stdout)
                        .lines()
                        .next()
                        .unwrap_or_default()
                );
            }
            _ => {
                ok = false;
                println!("MISSING {name}");
            }
        }
    }
    if !ok {
        bail!("install the missing tools (PHP 8.2+ via https://php.new)");
    }
    Ok(())
}
