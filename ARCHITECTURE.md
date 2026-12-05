<div align="center">

# Architecture

蔵人 · one Rust binary · pure core, I/O at the edges

[Layout](#layout) · [Data flow](#data-flow) · [Sync](#sync) · [Conventions](#conventions) · [Extending](#extending) · [Testing](#testing)

</div>

---

Most of kurodo is plain functions over plain data. Files, AnkiConnect and the
terminal are touched only at the edges, so everything in between is testable
without Anki.

## Layout

```
src/
├── main.rs            entry point, module map
├── cli.rs             clap definitions: every flag and its help text
├── commands/          one file per subcommand; thin, mostly printing
├── tui/               interactive browser
│   ├── app.rs           state and key handling (no drawing)
│   ├── view.rs          drawing (no state changes)
│   └── mod.rs           event loop; hands the terminal to $EDITOR / sync
├── kura/              the kura on disk
│   ├── mod.rs           Kura: open, find notes, resolve deck files, save
│   ├── config.rs        kura.kdl: discovery (walk up from $PWD), settings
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
│   └── mod.rs           fetch → plan, glued together
├── anki/              AnkiConnect: transport (client.rs), typed actions (api.rs)
├── markup.rs          ruby [base|ruby] and highlight <<…>>, as a rule table
├── pitch.rs           pitch patterns: mora splitting, validation, SVG
├── query.rs           search language for `ls` and the TUI filter
├── kdl_ext.rs         KDL helpers: located errors, strict accessors, literals
├── columns.rs         aligned columns, CJK-width aware
└── editor.rs          run $EDITOR on a note until it parses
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

Fetch is the only read, apply the only write. Planning is a function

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
- **Errors.** `anyhow` with context; KDL errors carry `file:line:column`.
  Kura problems are `Issue`s (error or warning), not early exits, so `check`
  reports all of them at once.

## Extending

| to add | touch |
|---|---|
| a field option | `FieldDef` and `read_fields` in `kura/notetype.rs`; `ensure_only_props` lists allowed keys |
| markup | one `Rule` in `markup.rs` (pattern, HTML, plain text) |
| a field derived from others (like `pitch-of`) | `sync::render_field` (used by sync, `show --html`, `export`); validation in `issues::note_problems` |
| a subcommand | a variant in `cli.rs`, a file in `commands/`, a line in `commands/mod.rs` |
| an AnkiConnect action | a typed method in `anki/api.rs` |
| a sync step | a `Change` in `plan.rs`, a pure planner, its place in `apply.rs` |

## Testing

`cargo test` runs offline. Unit tests sit next to their code: markup, query
parsing, KDL literal round-trips, snippets, pitch, deck naming, sync planning
(schema, notes, decks), and a TUI render through ratatui's `TestBackend`.
The fixture kura in `tests/fixtures/kura` mixes two note types that share a
CSS file.
