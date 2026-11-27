pub const HEADLINE: &str = "Rust backend · Rust wasm frontend — edited live";

pub const SUBHEAD: &str = "hot reload over one websocket, one m-js diff, zero page reloads";

pub const GAUGE_LABEL: &str = "rebuild pressure (live)";

pub const COUNTER_LABEL: &str = "add to the store";

pub const COUNTER_STEP: f64 = 1.0;

pub const BUILD_BUDGET_MS: f64 = 3000.0;

pub const BOOT_TOAST: &str = "wasm booted — rust side is live";

pub const HINTS: &[&str] = &[
    "app/**.rs → cargo + wasm-bindgen → /pkg → __M_BOOT__(t)",
    "web/**.css → cache-busted <link>, no redraw at all",
    "server/**.rs → cargo build → process re-exec → full reload",
    "$store.counter is on window, so it outlives every swap",
];
