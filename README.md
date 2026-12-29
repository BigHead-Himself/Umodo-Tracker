# Umodo-Tracker

**Tracker**, a main app of [Umodo](https://github.com/BigHead-Himself/Umodo-Core): first-party, its own process.
What you did, when, and what it was for.

| File | What |
|---|---|
| `src/model.rs` | Projects, tasks, the rules, and which time counts for what. |
| `src/lanes.rs`, `src/editor.rs` | The day, week or year in lanes, and what is changed by hand. |
| `src/review.rs` | Time that nobody has said anything about yet, with guesses. |
| `src/explore.rs` | Sessions, reports and the other saved searches. |
| `tests/` | Goes through the app as somebody does who uses it, on a made-up home. |
| `examples/look.rs` | Pictures of it, for looking at changes. |

It records nothing itself: trakore, a core service in Umodo-Core, does that. What is said by hand is a track of the kind `tracker.project`; what the rules find is worked out when it is looked at, and never stored.

The app talks to the core through `umodo-sdk` and draws with `metalcore`; what the main apps share is `umodo-kit`. All of
them are crates of Umodo-Core, pinned to one commit in `Cargo.toml` (`rev`) and fetched with git itself
(`.cargo/config.toml`), so with your GitHub login.

```
cargo test
cargo build --release
```

Umodo starts the app from its package. `umodo-pack` in Umodo-Core asks the program what it is (`--manifest`), makes the
package and puts it into a main folder, at `packages/apps/main/tracker/<version>`:

```
umodo-pack target/release/tracker.exe --to <main folder>
```
