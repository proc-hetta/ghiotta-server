# Development

[← Index](README.md)

## Workflow

```mermaid
flowchart LR
    plan["small step<br/>(one feature or fix)"] --> code["implement"]
    code --> checks["cargo fmt<br/>cargo clippy --all-targets<br/>cargo deny check advisories"]
    checks --> tests["throwaway tests<br/>(kept outside the repo)"]
    tests --> scen["scenario against a real matterjs-server<br/>+ matter.js virtual devices"]
    scen --> oa{"API types or handlers changed?"}
    oa -->|"yes"| diff["diff /openapi.json before/after"]
    oa -->|"no"| commit
    diff --> commit["commit: imperative subject, short why"]
    commit --> review["review round:<br/>best practices, duplication"]
    review --> plan
```

## Checks before a commit

```bash
cargo fmt --all
cargo clippy --locked --all-targets --all-features -- -D warnings   # pedantic is on in Cargo.toml
cargo deny check advisories                                          # no deny.toml: defaults
```

CI runs the first two on every push and pull request.

## Tests

Tests are **not** kept in the repository. Each change is checked with throwaway tests and scenarios kept outside it:

| Kind | What |
|---|---|
| Rust integration tests | copied into `tests/` temporarily, run, then removed (with any dev-dependency added for them) |
| Fake matterjs-server | a `tokio-tungstenite` server scripted per test: handshakes, error frames, timeouts, incompatible schemas, `wss://` |
| Virtual devices | matter.js virtual devices in Docker (light, outlets, sensors, cover, thermostat, air conditioner, fan, bridge) |
| Scenarios | end-to-end scripts against `ghcr.io/matter-js/matterjs-server:1.6.1` started with `--enable-test-net-dcl`: commissioning by QR, PIN and manual code, actions, SSE, presets, removal, restarts |
| OpenAPI | build with `--features openapi` at the base and at HEAD, fetch `/openapi.json` from both, diff ignoring descriptions; `openapi-spec-validator` |

## Conventions

| Area | Rule |
|---|---|
| Imports | one `use` per module; braces only for items of that module, never nested (`use axum::extract::{Path, State};`) |
| Layering | `matter/` knows no product concepts; `devices/` never builds frames; route files hold only handlers and their own request/response types; SQL lives in `db/` |
| Handlers | names are OpenAPI operation ids: don't rename them |
| Doc comments | `///` only where clippy requires them (`# Errors`, public items) and on API types (they become OpenAPI descriptions); not on unit-enum variants or `Action` variants (schema churn); plain `//` comments elsewhere |
| Crates first | look for a maintained crate before hand-writing extractors, response types or parsers |
| Errors | `thiserror` enums; `anyhow` only in `main`/startup |
| Locks | `parking_lot` for short critical sections, never across `.await`; `tokio::sync::Mutex` only where an await is inside |
| Numbers | ids are newtypes (`NodeId(u64)`, `EndpointId(u16)`); attributes and commands are types |
| Docs | diagrams in Mermaid |

## Adding things

### A new action

1. Add the variant to `models::action::Action` (fields with `schemars` ranges). `ActionKind` follows automatically.
2. If it needs a new command or attribute, add it to the cluster module in `src/matter/clusters/` (`command!` /
   `attribute!`), with ids and names from the [cluster reference](matterjs-reference/clusters/README.md).
3. Add the support rule in `devices/capabilities.rs::supports` (command + fallback attribute, or attribute presence).
4. Add the conversion and send in `devices/actions.rs::perform`, rejecting out-of-domain values and clamping to the
   device's range.
5. If presets should restore it, extend `PresetState` (`freeze` and `actions`, in a safe order).
6. Diff the OpenAPI document.

### A new device kind or field

1. Add the device type ids to `matter/device_types.rs` and map them in `projection::kind` (mind precedence order).
2. Add the attributes to the cluster module.
3. Add the field to `DeviceState` (`Option<T>` or `Option<Option<T>>` for nullable readings) and derive it in
   `projection::device`; add a readiness rule in `is_ready`.
4. Add unit conversions to `devices/units.rs`.
5. Check with a virtual device that the event stream publishes the field and only real changes.

### A new matterjs-server command

1. Add a struct with the `args` fields and implement `WsCommand { NAME, Response }`. Unit structs send `args: null`.
2. Call it with `matter.call(&cmd)` or `call_with_timeout` for long operations.
3. Map any new `error_code` or `reason` in `DeviceErrorKind`.

### A migration

```bash
diesel migration generate <name>      # write up.sql and down.sql
diesel migration run                  # then: diesel print-schema is applied to src/db/schema.rs (diesel.toml)
```

Migrations are embedded and run at startup; make them safe on a database with existing data, and make `down.sql`
either correct or explicitly refuse.
