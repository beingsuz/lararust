# Native codegen

The whole-stack translation (`compile-app`) works but overgenerates: 12,571 PHP files become 3.07M lines of Rust and a 1.1 GB binary, 90% of it vendor code. This plan replaces it with a codegen that emits light, typed Rust on Laravel for Rust. The whole-stack build stays as the behavioural reference the new output is gated against.

## Rules

1. Translate the application and its extensions. Vendor code is translated only when it has no Rust equivalent, and then only the functions and classes reachable from application code, never a whole package.
2. Never emit an implementation of something Rust already has. PHP builtins bind to `std` or an existing crate, Laravel APIs bind to `laravel-rust`, and only what has no equivalent goes into a small support crate, written once.
3. Emit static Rust. Types come from PHP type hints, model schemas, casts, and inference. A dynamic value is the fallback for a provably untyped expression, never the default.
4. Synchronous PHP stays plain `async fn` only where it awaits I/O. No boxed futures, no string dispatch, no per-call argument vectors for statically resolved calls.
5. Data stays data. Array literals, translations, and templates are not compiled into instruction streams.

## Pipeline

```
PHP source ─▶ typed IR ─▶ binding ─▶ Rust emit ─▶ gate against reference
```

- **Typed IR**: classes, methods, and expressions with resolved names and inferred types. Sources of truth, in order: declared types, model schema and casts from `analyze`, return types of bound APIs, local inference.
- **Binding table**: PHP symbol to Rust path, with argument adapters. One table for builtins (`strlen` → `str::len`, `json_encode` → `serde_json`), one for Laravel (`Model::where` → query builder, `Str::slug`, `Cache`, `Auth`, `Mail`, validation rules). A vendor symbol with no binding is translated by the same codegen and pulls in only what it reaches; the report lists every vendor symbol kept.
- **Emit**: idiomatic items in the Laravel for Rust layout (`src/models`, `src/http/handlers`, `src/actions`, `src/jobs`).

## UI

Laravel for Rust has no Blade, Livewire, or Filament. All three become native, written once and reused by every converted app.

| Layer | Approach |
|---|---|
| Blade | Compile templates to typed render functions; components and slots become functions. |
| Livewire | Native server for the Livewire wire protocol (snapshot, checksum, updates, calls, effects). The browser bundle is reused unchanged. Components become structs with typed state. |
| Filament | Native server side for panels, resources, forms, tables, and actions. Resource definitions convert to declarative schema values; the existing frontend assets are reused. |

## Milestones

| | Scope | Done when |
|---|---|---|
| N1 | Binding table and typed IR for models and their methods | Paymenter models compile on `laravel-rust` with no dynamic values in typed paths |
| N2 | Services, helpers, controllers, jobs, events, mail | API and non-UI routes pass the gate |
| N3 | Extensions on the same codegen | all bundled extension gates pass |
| N4 | Blade compiler | client-area pages match the reference HTML |
| N5 | Livewire server | client-area browser flows pass |
| N6 | Filament server | admin browser flows pass |

Each milestone reports generated lines per PHP line and binary size. Budget: at most 2 Rust lines per PHP line, and a release binary under 60 MB at N5.

## Not automatic

Expressions that stay untyped after inference fall back to a dynamic value and are listed in the report. Third-party packages without a binding (PDF rendering, OAuth server, audit log) are either bound to a Rust crate chosen once or translated by reachability. Reachability starts from routes, commands, jobs, listeners, and extension entry points; calls through a name only known at run time keep their possible targets and are listed in the report.
