<div align="center">

# 蔵人 · kurodo

**kura** 蔵 *storehouse* &nbsp;·&nbsp; **kurōdo** 蔵人 *keeper of the storehouse*

Anki notes, note types and styling as plain KDL files in git.<br>
Edit them in the terminal; `kurodo sync` pushes them into Anki.

[Setup](#setup) · [A kura](#a-kura) · [Commands](#commands) · [Sync](#sync) · [Architecture](ARCHITECTURE.md)

</div>

---

```console
$ cd ~/my-kura/decks              # anywhere inside a kura
$ kurodo ls Word:触
1721bd3da9  触れる  ふれる  touch, feel [neutral–formal]
69a9a5adbf  触る    さわる  touch, feel, handle [casual]
```

## Model

A **kura** $K$, a depot, is a directory with a `kura.kdl`, made up of decks.
In Anki it is one deck tree whose root is the kura's name $p$. Each note is

$$n = (\mathrm{id},\ \mathrm{type},\ \mathrm{deck},\ \mathrm{tags},\ \mathrm{fields}),$$

and sync makes Anki agree with $K$ on everything but scheduling:

$$\mathrm{sync} = \mathrm{apply} \circ \mathrm{plan}\big(\mathrm{render}(K),\ \mathrm{fetch}(\mathrm{Anki})\big)$$

and a dry run replaces $\mathrm{apply}$ with $\mathrm{print}$.

Any card layout works. Fields can carry **ruby** (`[漢字|かんじ]` → furigana,
`[汉字|hànzì]` → pinyin), a **highlight** (`<<…>>`), and a **pitch pattern**
(`LHL`) drawn as a graph over a reading.

kurodo finds its kura by walking up from the current directory to the first
`kura.kdl`. `--kura DIR` or `KURODO_KURA=DIR` overrides that.

### Design

Two properties are fixed and will not change:

- **Stateless.** kurodo keeps no database, cache or sync state. Everything it
  knows, ids included, is human-readable plaintext in the kura; a sync compiles
  the kura into Anki, nothing more.
- **One-way.** Sync runs kura → Anki, never back. The files in git are the
  single source of truth, written and edited by hand, so they stay
  readable: one KDL block per note, not a wall of CSV or JSON.

## Setup

1. Anki → Tools → Add-ons → Get Add-ons → `2055492159` (AnkiConnect); restart Anki.
2. `cargo install --git https://github.com/kernzerfall/kurodo` (or grab a release)
3. Inside a kura, with Anki running: `kurodo sync`

Notes already in Anki without a kurodo id (e.g. from an `.apkg`) are
**adopted** on the first sync when their `dupe-key` matches, keeping their reviews.

<details>
<summary>Trusting signed packages</summary>

Packages are signed with the key `5197 F836 293B 4457 C0A6  7B12 5368 5B85 91A0 1087`,
published at <https://github.com/kernzerfall.gpg>. Get it with:

```sh
curl -fsSL https://github.com/kernzerfall.gpg > kurodo.asc
```

**pacman** checks the `.pkg.tar.zst.sig` next to the package:

```sh
sudo pacman-key --add kurodo.asc
sudo pacman-key --lsign-key 5197F836293B4457C0A67B1253685B8591A01087
sudo pacman -U kurodo-*.pkg.tar.zst
```

</details>

## A kura

```
my-kura/
├── kura.kdl               kura name, settings
├── decks/                 deck files, any depth
│   ├── core.kdl
│   └── books/lotr.kdl
├── notetypes/
│   ├── _shared/base.css   CSS shared between note types (optional)
│   └── vocab/             one folder per note type
│       ├── notetype.kdl
│       └── *.html, *.css
└── media/                 files referenced from fields
```

`kurodo-core/tests/fixtures/kura/` is a small complete example.

### `kura.kdl`

```kdl
name "my-kura"                     // required: the root deck in Anki
anki-url "http://127.0.0.1:8765"   // AnkiConnect (default shown)
default-file "core"                // target of `kurodo add` without --file
```

Decks are **relative to the kura**, $\delta(d) = p \mathbin{\texttt{::}} d$:

| deck file | Anki deck |
|---|---|
| no `deck` | `my-kura` |
| `deck "Vocab"` | `my-kura::Vocab` |
| `deck "Books::LotR"` | `my-kura::Books::LotR` |

Kuras with different names can share an Anki profile, even a note type;
nothing a sync deletes lies outside its own kura.

### Note types · `notetypes/<slug>/notetype.kdl`

```kdl
name "Vocab v1"                    // Anki's name; changing it makes a NEW note type

fields {                           // Anki order; a hidden "ID" field is appended
    Word
    Reading
    Pitch pitch-of="Reading"       // pitch pattern, drawn over Reading
    Meaning
    Example markup=#true           // ruby and highlight apply here
    Notes markup=#true
}

dupe-key "Word" "Reading"          // duplicates, adoption; first = main field
summary "Word" "Reading" "Meaning" // list columns (default: first three fields)
css "../_shared/base.css" "style.css"

template "Recognition" {
    front "front.html"
    back "back.html"
}
```

- Deck files name a note type by **folder** (`notetype "vocab"`); Anki knows it by `name`.
- **Adding** a field is synced. **Renaming or removing** one is done in Anki
  first (Tools → Manage Note Types), then here.
- A layout that needs other fields is a new folder *and* a new `name`
  (`-v2`); switch existing notes in Anki with Browse → Change Note Type.
- Any number of note types per kura; `kurodo check` reports name clashes.

### Deck files · `decks/**/*.kdl`

```kdl
notetype "vocab"
deck "Books::LotR"
tags "books::lotr" "genre::fantasy" // one string per tag

note id="3f9a0c1d2e" {
    Word "mithril"
    Meaning "true-silver: a light, very hard metal mined in Moria"
    Example "Bilbo's coat was made of <<mithril>>."
    Notes """
        <img src="mithril_coat.jpg">
        [sound:mithril.mp3]
        """
    // per note, optional: deck "…", tags "…" "…"
}
```

- **`id`** links a note to Anki and its reviews. New notes have none; kurodo
  assigns one on `add` or the next sync. Never edit or copy an id.
- **Tags** can't contain whitespace (Anki splits on it); `check` rejects them.
- **`"""` blocks**: the closing line's indentation is stripped from every line.
- Comments and formatting survive every kurodo command.

### Markup

In fields with `markup=#true`; newlines become `<br>` in every field.

| source | HTML |
|---|---|
| `[base\|ruby]` | `<ruby>base<rt>ruby</rt></ruby>` |
| `<<text>>` | `<b class="hl">text</b>` (style `b.hl` in your CSS) |

### Pitch graphs

A field with `pitch-of="Reading"` holds a pattern over that reading: for
$n$ morae, $n+1$ points (the last one is the following particle); `-` may separate them.

$$\mathrm{Pitch} \in \lbrace \mathtt{L}, \mathtt{H} \rbrace^{n+1}$$

```kdl
Reading "はし"    // 橋 bridge, n = 2
Pitch "LHL"       // は low · し high · particle low
```

For 蜩 *ひぐらし* (heiban [0], $n = 4$), `Pitch "LHHHH"` renders as

<p align="center"><img src="assets/pitch-higurashi.svg" width="220" alt="pitch graph of ひぐらし: low, then high through the particle"></p>

<details>
<summary>Generated SVG</summary>

```html
<svg class="pitch" viewBox="0 0 110 50" style="width:5.5em;height:2.5em" role="img" aria-label="ひぐらし LHHHH">
<polyline class="pitch-line" points="11,19 33,5 55,5 77,5 96,5" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>
<circle class="pitch-dot" cx="11" cy="19" r="3" fill="currentColor"/>
<circle class="pitch-dot" cx="33" cy="5" r="3" fill="currentColor"/>
<circle class="pitch-dot" cx="55" cy="5" r="3" fill="currentColor"/>
<circle class="pitch-dot" cx="77" cy="5" r="3" fill="currentColor"/>
<circle class="pitch-next" cx="99" cy="5" r="3" fill="none" stroke="currentColor" stroke-width="1.2"/>
<text class="pitch-mora" x="11" y="44" font-size="20" text-anchor="middle" fill="currentColor">ひ</text>
<text class="pitch-mora" x="33" y="44" font-size="20" text-anchor="middle" fill="currentColor">ぐ</text>
<text class="pitch-mora" x="55" y="44" font-size="20" text-anchor="middle" fill="currentColor">ら</text>
<text class="pitch-mora" x="77" y="44" font-size="20" text-anchor="middle" fill="currentColor">し</text>
</svg>
```

</details>

Sync renders it as an inline SVG that already contains the reading, so a
template shows one or the other:

```html
<div class="reading">{{#Pitch}}{{Pitch}}{{/Pitch}}{{^Pitch}}{{Reading}}{{/Pitch}}</div>
```

<details>
<summary>Mora counting and styling</summary>

- Small ゃゅょぁぃぅぇぉゎ (and katakana) join the kana before; ん, っ, ー count on
  their own; any other character counts as one.
- Drawn in `currentColor`, scales with font size. Classes: `svg.pitch`,
  `.pitch-line`, `.pitch-dot`, `.pitch-next`, `.pitch-mora`.
- `kurodo check` reports patterns whose length isn't $n+1$.

</details>

## Commands

| command | |
|---|---|
| `kurodo` · `kurodo tui` | interactive browser |
| `kurodo ls [QUERY…]` | list notes (`-l` deck and file, `--ids` ids only) |
| `kurodo show ID` | a note as written (`--html`: as sent to Anki) |
| `kurodo add [FIELD=VALUE…]` | add a note; no fields → `$EDITOR` |
| `kurodo edit ID` | edit in `$EDITOR` |
| `kurodo rm ID…` | remove notes |
| `kurodo mv ID… --to FILE` | move to another deck file (same note type) |
| `kurodo mv ID… --deck DECK` · `--file-deck` | set or clear a note's own deck |
| `kurodo new-deck PATH [--deck D] [-t TAG]` | new deck file, e.g. `books/lotr --deck Books::LotR` |
| `kurodo decks` · `kurodo types` | list deck files · note types |
| `kurodo check` | validate offline; exit ≠ 0 on errors |
| `kurodo sync` | push to Anki (`-n`, `--prune`, `--ankiweb`) |
| `kurodo export` | all notes as JSON, fields rendered |
| `kurodo export-apkg FILE [QUERY…]` | an Anki package for publishing ([feature `apkg`](#publishing-apkg)) |
| `kurodo init DIR --from-apkg FILE` | a new kura from an Anki package, once ([feature `apkg`](#starting-from-an-anki-deck)) |

IDs take any unique prefix (`kurodo edit 9c16`); deck files any unique name
(`core`, `books/lotr`, `lotr`).

```fish
kurodo add Word=魔法 Reading=まほう Meaning=magic Example='<<魔法>>を[集|あつ]める'
kurodo add -f lotr -t ch01            # blank note in the editor
kurodo mv 9c16 0e88 --to lotr
kurodo rm (kurodo ls --ids tag:old)  # $(…) in bash/zsh
```

### Existing words

`add` looks up the main field (first `dupe-key` field, markup ignored) across
the kura. On a hit it shows the matches and asks:

- `y`: already covered; nothing is added, your draft is printed for merging;
- `n`: add anyway (e.g. a homograph).

Without a terminal it refuses; `--force` adds after you've checked.

### Queries

A note matches when **every** term matches. Case and markup are ignored, so
`[漢字|かんじ]` matches both 漢字 and かんじ.

| term | matches |
|---|---|
| `魔法` | any field contains 魔法 |
| `Word:魔` | field Word contains 魔 |
| `deck:books` | Anki deck (kura name included) contains "books" |
| `tag:ch01` | a tag contains "ch01" |
| `type:vocab` · `file:core` · `id:3fa` | note type · deck file · id prefix |
| `-term` | negation |

<details>
<summary>TUI keys</summary>

`/` filter · `j` `k` move · `J` `K` scroll note · `e` ⏎ edit · `a` add ·
`d` delete · `m` move · `s` sync · `S` dry run · `r` reload · `?` help · `q` quit

</details>

## Sync

```fish
kurodo sync            # apply
kurodo sync -n         # dry run
kurodo sync --prune    # also delete notes in the kura's decks whose id is gone
kurodo sync --ankiweb  # then sync Anki with AnkiWeb
```

Refuses while `kurodo check` has errors. Notes are matched by id, otherwise
adopted by `dupe-key`. Then, in this order:

1. note types: create; update templates and CSS; add fields and templates
2. media: upload files Anki lacks (by name)
3. decks: create missing targets
4. notes: add; update changed fields; add missing tags; move cards to their deck
5. `--prune`: delete notes whose id is gone
6. delete the kura's decks left empty

For tags and decks that means

$$T_\text{Anki}' = T_\text{Anki} \cup T_K, \qquad \text{delete } D \iff D \sqsubset p\ \wedge\ \nexists\ d \in \delta(K):\ d \sqsubseteq D\ \wedge\ \mathrm{cards}'(D) = \varnothing,$$

where $\sqsubseteq$ is "is or lies below" in the deck tree. Deck names compare
case-insensitively, as in Anki.

`check` (and so sync) also warns about duplicate `dupe-key`s across files and
about media referenced in fields but missing from `media/`.

**Guarantees**

- Scheduling and review history are never written.
- Tags are only added; Anki's own (`leech`) stay.
- Fields and templates that exist only in Anki stay.
- Nothing outside the kura is deleted; a deck still holding cards is never deleted.

**Caveats**

- Edits made in Anki are overwritten on the next sync.
- Media is matched by file name: to replace a file, rename it.
- Cards Anki can't load (e.g. their deck vanished) are reported, and their
  notes get a move to their deck. Anki's Tools → Check Database repairs them too.
- A note open in Anki's browser can't be updated; close it before syncing.

## Publishing (.apkg)

A kura repository can publish its decks as Anki packages for people who
don't use kurodo. Built with the `apkg` feature
(`cargo install --git … --features apkg`):

```fish
kurodo export-apkg my-kura.apkg              # every note
kurodo export-apkg n5.apkg tag:n5            # a query, as for `ls`
kurodo export-apkg my-kura.apkg --format latest
```

`--format legacy` (the default) imports into every Anki since 2.1, like
Anki's own "Support older Anki versions"; `--format latest` is Anki's
current, zstd-compressed format, for Anki 2.1.50 and later.

Packages are **deterministic**: the same kura and timestamp give the same
bytes. A note's Anki guid is its kurodo id, other ids are hashed from names,
and every modification time is the timestamp: `--timestamp SECONDS`,
`$SOURCE_DATE_EPOCH`, or by default the last git commit that touched the kura.
Notes need ids, so `kurodo sync` (or `kurodo add`) must have given them one.

Importing a newer package updates the notes of an older one; an older or
equal one changes nothing. An import never deletes, so notes and decks a
release drops stay with people who imported them. When a release changes a
note type's fields or templates, import it with *Merge note types* and
*Update notes: Always*; otherwise Anki copies the note type and skips its
notes. To keep your own Anki in step with a kura, use `sync`.

## Starting from an Anki deck

With the `apkg` feature, `init` turns an Anki package into a **new** kura,
once, to start from a deck you already have:

```fish
# in Anki: Export → Anki Deck Package (either format), or a package from elsewhere
kurodo init ~/my-kura --from-apkg Japanese.apkg   # --name NAME: the root deck
cd ~/my-kura; git init; kurodo check
kurodo sync -n    # adopts the notes already in Anki (same first field), keeping reviews
```

It is a bootstrap, not a way back from Anki: it only writes into a new or
empty directory outside any kura, never overwrites a file, and never reads
Anki into an existing kura. From then on the kura is the source of truth.

The result is deterministic. Notes keep the kurodo ids of packages made by
`export-apkg` and otherwise get ids derived from their Anki guid; there is one
deck file per deck and note type, tags all of a file's notes share go on its
`tags` line, and field HTML is kept as is (`<br>` becomes a line break, no
markup). The kura's name is the top-level deck all notes share, or `--name`.
Cloze note types and fields named `Deck`, `Tags` or `Id` are refused. A note
whose cards sat in several decks follows its first card's deck.

## Development

`cargo test` runs offline against the fixture kura. Code layout, data flow
and extension points: [ARCHITECTURE.md](ARCHITECTURE.md).

The `apkg` feature (`--features apkg`, or `--all-features`) adds
`export-apkg` and `init --from-apkg`; it compiles SQLite and zstd from source, so it needs a C compiler.

`packaging/release.sh` builds the release archives into `dist/`: a static
Linux binary (`x86_64-linux.tar.gz`) and a Windows one (`x86_64-windows.zip`),
each holding a `kurodo/` directory, plus `SHA256SUMS`. It builds with all features. It needs the rustup targets
`x86_64-unknown-linux-musl` and `x86_64-pc-windows-gnu`, `musl-gcc` (for SQLite in
the static binary), a MinGW-w64 cross compiler, `cargo-about` and `zip`.

Every archive and package ships `THIRD-PARTY-LICENSES`.
It is generated at build time and not kept in git; `release.sh` and the PKGBUILD
do this themselves. By hand (a license not accepted in `packaging/about.toml`
makes it fail):

```sh
cargo about generate --all-features --fail -c packaging/about.toml -o packaging/THIRD-PARTY-LICENSES packaging/about.hbs
```

## License

[EUPL-1.2](LICENSE)
