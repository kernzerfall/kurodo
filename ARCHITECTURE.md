<div align="center">

# Architecture

蔵人 · a library and a frontend · pure core, I/O at the edges

[Layout](#layout) · [Data flow](#data-flow) · [Sync](#sync) · [Conventions](#conventions) · [Extending](#extending) · [Testing](#testing)

</div>

---

Most of kurodo is plain functions over plain data. Files, AnkiConnect and the
terminal are touched only at the edges, so everything in between is testable
without Anki.

The repository is a Cargo workspace of three crates; the root `Cargo.toml`
holds only what they share (version, license, release profile):

- **`kurodo-core`** (library): the kura, rendering, search and sync. It is
  meant to be embedded in other tools (an mpv mining script, …), so it never
  prints, never reads the environment or the working directory, and returns
  typed errors. It opens the kura directory it is given; debug output goes
  through the `log` crate.
- **`kurodo`** (binary, in `kurodo/`): the user interface. It finds
  the kura, parses arguments, asks questions, runs `$EDITOR` and the TUI,
  and prints. Hints that name kurodo's commands and flags (`see kurodo
  list`, `--file`, `sync --prune`) are added here, on top of the library's
  errors and warnings.
- **`kurodo-apkg`** (library and binary, in `kurodo-apkg/`): Anki packages,
  on top of `kurodo-core`: `init` bootstraps a new kura from a package,
  `export` publishes a kura as one. Apart from `kurodo` on purpose, and the
  only crate with SQLite, zip and zstd. Like the core, its library builds
  everything in memory and writes no files.

## Layout

```
kurodo/src/            the CLI and TUI
├── main.rs            entry point, module map
├── cli.rs             clap definitions: every flag and its help text
├── locate.rs          find the kura: --kura / KURODO_KURA, else walk up from $PWD
├── commands/          one file per subcommand; thin, mostly printing
│   └── mod.rs           dispatch; lookups in CLI terms (cwd-relative paths, hints)
├── tui/               interactive browser
│   ├── app.rs           state and key handling (no drawing)
│   ├── view.rs          drawing (no state changes)
│   └── mod.rs           event loop; hands the terminal to $EDITOR / sync
├── columns.rs         aligned columns, CJK-width aware
└── editor.rs          run $EDITOR on a note until it parses; y/n prompts

kurodo-core/src/       the library
├── lib.rs             crate docs, re-exports
├── error.rs           Error and the specific error types it wraps
├── kura/              the kura on disk
│   ├── mod.rs           Kura: open, find notes, resolve deck files, save
│   ├── config.rs        kura.kdl: settings
│   ├── notetype.rs      notetype.kdl + templates + CSS → NoteType
│   ├── depot.rs         the kura's deck tree: d ↦ name::d, case-insensitive
│   ├── deck_file.rs     one deck file: header + note nodes, format-preserving
│   ├── note.rs          Note: read-only view, file defaults applied
│   ├── edit.rs          add / replace / remove / move notes, set deck, assign ids
│   ├── ids.rs           id generation
│   ├── issues.rs        validation: `kurodo check`, gate for sync
│   └── snippet.rs       one note as editable text (show / add / edit)
├── sync/              kura → Anki
│   ├── state.rs         fetch: what Anki has, as plain structs
│   ├── render.rs        Note → what Anki stores (fields → HTML)
│   ├── schema.rs        plan note type changes            pure
│   ├── notes.rs         plan note changes                 pure
│   ├── decks.rs         plan deck creation and deletion   pure
│   ├── plan.rs          Change, Plan; how they print
│   ├── apply.rs         send a plan to Anki
│   └── mod.rs           the steps (preflight → connect → assign ids → plan → apply), and run()
├── anki/              AnkiConnect: transport (client.rs), typed actions (api.rs)
├── markup.rs          ruby [base|ruby] and highlight <<…>>, as a rule table
├── pitch.rs           pitch patterns: mora splitting, validation, SVG
├── query.rs           search language for `ls` and the TUI filter
└── kdl_ext.rs         KDL helpers: located errors, strict accessors, literals

kurodo-apkg/src/       Anki packages: library (lib.rs …) and binary (main.rs …)
├── lib.rs             build() → Package; Package::write streams the zip (legacy or latest) into any Write + Seek
├── collection.rs      the collection, schema 11 (legacy) or 18 (latest), in an in-memory SQLite database
├── bootstrap.rs       a package (either format) → the files of a new kura, in memory
├── proto.rs           just enough protobuf for the latest format's settings and media index
├── template.rs        which cards a note gets: Anki's "front shows a field" rule
├── main.rs, cli.rs    the `kurodo-apkg` binary
├── init.rs            `init`: writes a NewKura into a new or empty directory, outside any kura
├── export.rs          `export`: notes by query, timestamp from git, atomic write
└── locate.rs          finding the kura, as `kurodo` does
```

## Data flow

```
              Kura::open                notes()
   disk  ─────────────▶  Kura  ─────────────────▶  [Note]  ──▶  ls · show · query · TUI
                          │ ▲
               edit.rs    │ │  save()   (only files that changed)
                          ▼ │
                    KDL documents in memory
```

A `Note` is an immutable snapshot. Every change goes through a `Kura` method
in `edit.rs`; `Kura::save` writes back the documents that are dirty.

## Sync

```
   Kura ──render──▶ [Rendered] ─┐
                                ├──▶ schema::plan ┐
   Anki ──fetch───▶ ModelState  │    notes::plan  ├──▶ Plan ──apply──▶ Anki
                    [AnkiNote] ─┤    decks::plan  ┘      │
                    kura decks  ┘                        └──print──▶ dry run
```

The whole sync lives in the library: `sync::run` does every step, and the
CLI calls the steps one by one only to print between them (and to stop
after planning in a dry run). Fetch is the only read, apply the only write.
Planning is a function

$$\mathrm{plan} : \mathrm{Rendered}^* \times \mathrm{AnkiState} \to \mathrm{Change}^* \times \mathrm{Warning}^*$$

with no I/O; a dry run prints the same plan that `sync` would apply.

**Matching.** A kura note $n$ is paired with the Anki note $a$ where
$\mathrm{id}(a) = \mathrm{id}(n)$; failing that, with an id-less $a$ where
$\mathrm{key}(a) = \mathrm{key}(n)$ (adoption). Unpaired Anki notes inside
the kura are orphans: reported, or deleted with `--prune`.

**Apply order.** Each step needs the previous one:

| # | step | requires |
|:-:|---|---|
| 1 | note types, fields, templates, CSS | |
| 2 | media | |
| 3 | create decks | |
| 4 | `addNotes` | 1, 3 |
| 5 | updates and moves, batched via `multi` | 1, 3 |
| 6 | delete notes (`--prune`) | |
| 7 | delete emptied decks, re-checked just before | 5, 6 |

**Robustness.** `cardsInfo` answers `{}` for a card Anki can't load (e.g.
its deck is gone). Such a card is counted as unreadable, a warning names the
count, and its note gets a move to its kura deck.

## Conventions

- **Reading and writing are separate.** `Note` is read-only; `edit.rs` is the
  only path to change a kura.
- **Files keep their formatting.** Deck files are edited as KDL nodes, never
  regenerated. New text comes from `kdl_ext::literal` and `snippet::generate`.
- **Planning is pure.** `schema`, `notes` and `decks` take data and return a
  `Plan`; their tests need no Anki.
- **Decks compare like Anki's.** Use `depot::same_deck` and
  `depot::at_or_below`, never `==` on deck names.
- **Errors.** The library returns typed errors (`kurodo_core::Error` and
  the types it wraps); an error's message describes it alone and its cause
  is its `source()`, so `{:#}` reads `decks/core.kdl:#3: pitch pattern …`.
  KDL errors carry `file:line:column`. The CLI uses `anyhow` on top. Kura
  problems are `Issue`s (error or warning), not early exits, so `check`
  reports all of them at once. Sync warnings and apply failures are typed
  too (`sync::Warning`, `sync::Failure`).
- **The library is quiet.** No printing, no prompts, no environment or
  working directory; `log::debug!` at most.

## Extending

| to add | touch |
|---|---|
| a field option | `FieldDef` and `read_fields` in `kura/notetype.rs`; `ensure_only_props` lists allowed keys |
| a library error | a variant in `error.rs` (or the module's own error type), message without its cause |
| markup | one `Rule` in `markup.rs` (pattern, HTML, plain text) |
| a field derived from others (like `pitch-of`) | `sync::render_field` (used by sync, `show --html`, `export`); validation in `issues::note_problems` |
| a subcommand | a variant in `cli.rs`, a file in `kurodo/src/commands/`, a line in `commands/mod.rs` |
| an AnkiConnect action | a typed method in `anki/api.rs` |
| a sync step | a `Change` in `plan.rs`, a pure planner, its place in `apply.rs` |

## Testing

`cargo test` runs offline and covers all three crates. Unit tests sit next to
their code: markup, query parsing, KDL literal round-trips, snippets, pitch,
deck naming, sync planning (schema, notes, decks), kura discovery, and a TUI
render through ratatui's `TestBackend`, and in `kurodo-apkg` package
building (both formats, byte-for-byte determinism) and bootstrapping. The fixture kura in
`kurodo-core/tests/fixtures/kura` mixes two note types that share a CSS
file.
