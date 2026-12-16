<img src="docs/rustex1.png" width="128" alt="An orange R shaped like a reload arrow around a spark">

# rustex1

Build web apps with Rust on the server and in the browser. When you're tracking
down a UI bug, a page refresh can wipe out the state you just spent several
minutes setting up.

**Hot reload keeps your stores intact.** Save a frontend Rust file and the
development server swaps the new WebAssembly build into your open tab. You can
change a button's click handler and try it again with the same counter value.
If the build fails, the last working version stays on screen.

![The demo shows two hot swaps and a counter that still reads 10](docs/demo.png)

## Quick Start

From the repository root, use `rustup` and Cargo to set up the demo and start
the server. You only need the first two commands once.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.129 --locked
cargo run -p rustex1-server
```

Open <http://127.0.0.1:3001>, click **+10** and change `HEADLINE` in
[`app/src/demo.rs`](app/src/demo.rs). Save the file. The heading changes and
the counter stays at **10**.

See the [development guide](AGENTS.md#development) for launcher options or
[use the kit in your own app](AGENTS.md#using-rustex1-in-another-app).
