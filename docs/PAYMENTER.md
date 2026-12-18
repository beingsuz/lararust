# Paymenter on Laravel for Rust

Goal: convert Paymenter (Laravel 13, Livewire 4, Filament 5) to Laravel for Rust, and convert every
extension an admin uploads, automatically, with each converted unit proven against the PHP original
before it serves traffic.

Decisions (2026-12-17):

- UI (revised 2026-12-17): translate the whole stack instead of rewriting it. Paymenter's own code and
  the vendor code it runs on (Laravel, Livewire, Filament, Blade) compile to Rust with `phpx` over a
  PHP-compatible runtime, so the existing client area, admin panel and every future release convert
  automatically. Measured: typical requests load 1,547 classes (289k lines of PHP); `phpx` translates
  100% of Paymenter's own files in v1.0.0, v1.4.5 and current, and 99.6% of all 21,104 vendor files.
- Extensions: native. Converted extensions compile into the main binary; the app swaps to the new
  binary after the gate passes. Same trust level as PHP extensions today.
- Base: this fork of lararust. Paymenter-specific work lives behind `lararust paymenter ...` and in
  the `paymenter-ext` crate.

## Starting point (measured)

| Paymenter | Size |
|---|---|
| `app/` PHP | 521 files, 30.3k lines |
| Livewire components | 39 files, 3.3k lines |
| Filament admin (`app/Admin`) | resources, pages, clusters |
| Models | 57 files |
| Migrations | 76 |
| Blade views | 108 |
| Bundled extensions | 15 (4 gateways, 8 servers, 3 others), 7.5k lines |

Extension surface actually used by the bundled extensions:

- Servers: `getConfig`, `testConfig`, `getProductConfig`, `getCheckoutConfig`, `createServer`,
  `suspendServer`, `unsuspendServer`, `terminateServer`, `upgradeServer`, `getActions`, `ssoLink`.
- Gateways: `pay`, `webhook`, `refund`, `supportsRefunds`, billing agreements, `charge`,
  subscriptions.
- Others: `boot` registering routes, event listeners, views, Livewire components, Filament
  resources, own models and migrations.
- Facades: `Http` (13), `Route` (7), `Event` (5), `Auth`, `View`, `Cookie`, `Schema`; models
  `Service`, `User`, `Invoice`, `Order`, `InvoiceTransaction`; `ExtensionHelper`.

lararust targets laravel-rust 0.1.4; laravel-rust is at 0.4.0 (2026-12-16) with breaking changes.

## Architecture

```
            ┌──────────── front door (Rust, laravel-rust 0.4) ────────────┐
request ──► │ native route? ── yes ──► Rust handler                       │
            │      └─ no ──────────► proxy to Paymenter PHP (FPM/Octane)  │
            └─────────────────────────────────────────────────────────────┘
                    both share one MySQL/MariaDB database
```

- The PHP app stays live behind the front door until every route is native, so Paymenter keeps
  working at every step.
- `paymenter-ext` crate: Rust traits mirroring the PHP contracts (`Extension`, `Server`, `Gateway`,
  `Other`), config schema types (the `getConfig` arrays), `ExtensionHelper` host calls, and an
  `inventory` registry so converted extensions register without hand-written glue.
- Converted extensions are crates under `extensions/{Servers,Gateways,Others}/<Name>/`, added to
  the workspace by the build pipeline.

## Extension conversion pipeline

1. Upload zip (existing `UploadExtensionService` rules: zip only, find class extending
   `Extension`/`Server`/`Gateway`).
2. Parse with tree-sitter-php. Deterministic generators for: `#[ExtensionMeta]`, `getConfig`
   arrays, models, migrations, `Route::` registrations, `Event::listen`, FormRequest rules,
   `Http::` chains to the laravel-rust HTTP client.
3. Method bodies the generators don't cover go to the agent loop (existing `port` machinery).
4. Gate: the same calls run against the PHP extension and the Rust one with a recorded upstream
   (Pterodactyl/Stripe/etc. HTTP replayed from a cassette), comparing return values, outgoing HTTP
   requests and DB changes.
5. Pass: `cargo build --release`, swap binary, restart. Fail: extension keeps running in PHP
   through the front door; admin sees the gate report.

## Shadow verification

An upload that passes only the generated scenario is registered as `runs: "php-shadow"`: it keeps
running in PHP while the recorder captures its real production calls.

- `lararust ext-shadow-install --php-app <dir> --extension <Name>` copies `App\Lararust\ShadowRecorder`
  into the app and changes one line of `ExtensionHelper::getExtension` to
  `ShadowRecorder::instantiate(...)`. For watched extensions that returns a generated subclass whose
  public methods record the call and then run the original (`instanceof`, `method_exists` and the
  class basename are unchanged); any recorder error falls back to the plain instance.
- Each outermost call stores class, method, config, arguments (models as class + key), the rows read
  (argument models and their loaded relations, plus every model retrieved during the call), every
  HTTP request with the real response, write statements with insert ids, auth id, start and end time,
  and the result or exception, in `storage/app/lararust-shadow/recordings/<Name>/`. Config values whose
  names look secret become `lararust-secret-<hmac>` everywhere in the record; auth, cookie, token and
  signature headers become `[redacted]`. Records over 1 MiB keep only metadata; the folder rotates at
  64 MiB or 2000 files (`settings.json`).
- `lararust ext-shadow <crate> --php-app <dir> [--recordings <dir>] [--promote-after N]` rebuilds a
  fixture from the recorded rows (SQLite ids aligned with production inserts), replays the recorded
  responses, and runs the gate: Rust must equal the seeded PHP original exactly. The seeded PHP output
  must also equal the production record, except values that change with the RNG seed (found by a
  second PHP run with another seed) and timestamps inside the call's window; anything else makes the
  call inconclusive.
- Promotion to `native` needs N distinct passing calls (method, arguments, config and responses), at
  least one passing call per recorded method and no failing call. Promotion stops the recording.

## UI

- Client area: each Livewire component becomes an Inertia page/partial plus a Rust handler that
  provides its props and actions. Themes (Blade) become React layouts.
- Admin: generator reads Filament resource definitions (form schema, table columns, actions,
  filters) into a declarative admin spec, rendered by one React admin kit. Extension Filament
  resources go through the same generator.

## Phases

| Phase | Output | Gate |
|---|---|---|
| P0 | lararust on laravel-rust 0.4; Paymenter dev stack (PHP + MariaDB in Docker); `analyze` runs on Paymenter | fixtures green on 0.4; analyze report for Paymenter |
| P1 | MySQL/MariaDB recording + gating (lararust is SQLite-only today); all 76 migrations + 57 models generated | schema dump identical PHP vs Rust; models compile |
| P2 | Paymenter API (`routes/api.php`) native | `gate` all API routes |
| P3 | `paymenter-ext` crate + extension converter; all 8 server and 4 gateway extensions | per-extension gate with HTTP cassettes |
| P4 | Upload → convert → build → gate → swap pipeline | upload a third-party extension end to end |
| P5 | Others extensions (Affiliates, Announcements, DiscordNotifications) | gate |
| P6 | Client area Inertia rewrite | browser flow cases (session/CSRF) |
| P7 | Admin generator from Filament resources | admin flows |
| P8 | PHP removed from the front door | full suite with no proxy |

## Open risks

- laravel-rust is beta and moves fast (0.1 → 0.4 in two weeks); pin versions and run the gate on
  every bump.
- Rust build per upload takes minutes; incremental builds and a warm `target/` cache are required.
- Session/cookie compatibility between PHP and Rust while both serve the same users.
- Paymenter upstream keeps changing; conversion is re-run per Paymenter release, not a one-off.

## Whole-stack compilation (milestones)

| Milestone | Output | Gate | Status |
|---|---|---|---|
| W1 | Object model: class table with inheritance, interfaces, late static binding, magic methods (`__get`, `__set`, `__call`, `__callStatic`, `__toString`, `__invoke`, `__clone`), ArrayAccess/Countable/IteratorAggregate, closure binding | `phpx-diff` cases; all extension gates stay green | done |
| W2 | Runtime classes and extensions Laravel boots on: Exception hierarchy, Closure, SPL, Reflection, DateTime, PDO over the app database, filesystem, sessions, `mbstring`/`ctype`/`iconv`/`openssl` subsets | per-extension differential tests against PHP | DateTime, PDO, filesystem/SPL done; serialize, string/math, openssl/runtime in progress |
| W3 | Tree-shaken translation of app + vendor into per-package crates; Laravel boots and serves the recorded requests | `lararust gate` on the recordings, served by the translated app | all 2603 traced files translate with no gaps and the app links; booting |
| W4 | Livewire and Filament pages, Blade compiled to PHP then to Rust | browser flows recorded against PHP | not started |
| W5 | Queues, scheduler, mail, console commands | recorded job and command runs | not started |
