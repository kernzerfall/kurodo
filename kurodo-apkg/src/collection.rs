//! The collection inside a package, built in an in-memory SQLite database
//! and returned as bytes: Anki's legacy schema 11 (note types, decks and
//! settings as JSON in `col`), or the newer schema 18 (their own tables,
//! settings as protobuf). Notes and cards look the same in both.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::{Connection, Transaction, params};
use serde_json::{Value, json};

use crate::proto::Writer;
use crate::{Error, Ids, PackedNote, decks_with_parents, stable_id, template};
use kurodo_core::kura::NoteType;

/// Separates field values in `notes.flds`, and deck names' parts in schema 18.
const SEPARATOR: &str = "\x1f";
/// The collection's built-in deck and options group.
const DEFAULT_DECK: i64 = 1;
const DEFAULT_CONF: i64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schema {
    Legacy11,
    Latest18,
}

/// Note types by Anki name, with their ids.
type Models<'a> = BTreeMap<&'a str, (i64, &'a NoteType)>;
/// Decks by lower-cased name: id and name.
type Decks = BTreeMap<String, (i64, String)>;

/// The collection image, and how many cards it holds.
pub fn build(notes: &[PackedNote], timestamp: i64, schema: Schema) -> Result<(Vec<u8>, usize), Error> {
    let mut db = Connection::open_in_memory()?;
    if schema == Schema::Latest18 {
        // Anki's case-insensitive collation for names, which schema 18 declares.
        db.create_collation("unicase", |a, b| unicase::UniCase::new(a).cmp(&unicase::UniCase::new(b)))?;
    }
    db.execute_batch(match schema {
        Schema::Legacy11 => SCHEMA_11,
        Schema::Latest18 => SCHEMA_18,
    })?;

    let mut by_name = BTreeMap::new();
    for note in notes {
        by_name.entry(note.notetype.name.as_str()).or_insert(note.notetype);
    }
    let mut model_ids = Ids::new("note type");
    let models: Models = by_name
        .into_iter()
        .map(|(name, nt)| Ok((name, (model_ids.get(&model_key(name))?, nt))))
        .collect::<Result<_, Error>>()?;

    // Anki ignores case in deck names: one deck per lower-cased name.
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for deck in decks_with_parents(notes.iter().map(|n| n.rendered.deck.as_str())) {
        names.entry(deck.to_lowercase()).or_insert(deck);
    }
    let mut deck_ids = Ids::new("deck");
    let decks: Decks = names
        .into_iter()
        .map(|(key, name)| Ok((key.clone(), (deck_ids.get(&format!("kurodo:deck:{key}"))?, name))))
        .collect::<Result<_, Error>>()?;

    let tx = db.transaction()?;
    match schema {
        Schema::Legacy11 => write_col_11(&tx, &models, &decks, timestamp)?,
        Schema::Latest18 => write_col_18(&tx, &models, &decks, timestamp)?,
    }
    let cards = write_notes(&tx, notes, &models, &decks, timestamp, schema)?;
    tx.commit()?;
    let image = db.serialize(rusqlite::MAIN_DB)?.to_vec();
    Ok((image, cards))
}

/// The stand-in `collection.anki2` of a newer-format package: older Anki
/// versions import this one note, which asks to update Anki.
pub fn update_notice(timestamp: i64) -> Result<Vec<u8>, Error> {
    let message = "Please update to the latest Anki version, then import the .colpkg/.apkg file again.";
    let notetype = NoteType {
        slug: "basic".into(),
        name: "Basic".into(),
        fields: ["Front", "Back"]
            .map(|name| kurodo_core::kura::notetype::FieldDef {
                name: name.into(),
                markup: false,
                pitch_of: None,
            })
            .to_vec(),
        dupe_key: vec!["Front".into()],
        summary: vec!["Front".into()],
        css: String::new(),
        templates: vec![kurodo_core::kura::Template {
            name: "Card 1".into(),
            front: "{{Front}}".into(),
            back: "{{FrontSide}}<hr id=answer>{{Back}}".into(),
        }],
    };
    let rendered = kurodo_core::sync::Rendered {
        id: "update-anki".into(),
        model: notetype.name.clone(),
        deck: "Default".into(),
        tags: Vec::new(),
        fields: vec![
            ("Front".into(), message.into()),
            ("Back".into(), String::new()),
            ("ID".into(), String::new()),
        ],
        label: String::new(),
    };
    let notes = [PackedNote { rendered, notetype: &notetype }];
    Ok(build(&notes, timestamp, Schema::Legacy11)?.0)
}

fn write_notes(
    tx: &Transaction,
    notes: &[PackedNote],
    models: &Models,
    decks: &Decks,
    ts: i64,
    schema: Schema,
) -> Result<usize, Error> {
    let card_data = match schema {
        Schema::Legacy11 => "",
        Schema::Latest18 => "{}",
    };
    let mut note_ids = Ids::new("note");
    let mut card_ids = Ids::new("card");
    let mut cards = 0;
    let mut insert_note =
        tx.prepare("INSERT INTO notes VALUES (?1, ?2, ?3, ?4, -1, ?5, ?6, ?7, ?8, 0, '')")?;
    let mut insert_card = tx
        .prepare("INSERT INTO cards VALUES (?1, ?2, ?3, ?4, ?5, -1, 0, 0, ?6, 0, 0, 0, 0, 0, 0, 0, 0, ?7)")?;
    for (position, note) in notes.iter().enumerate() {
        let r = &note.rendered;
        let nid = note_ids.get(&format!("kurodo:note:{}", r.id))?;
        let (mid, nt) = models[note.notetype.name.as_str()];
        let did = decks[&r.deck.to_lowercase()].0;
        let values: Vec<&str> = r.fields.iter().map(|(_, v)| v.as_str()).collect();
        let sort_field = strip_html(values.first().copied().unwrap_or_default());
        let tags = match r.tags.is_empty() {
            true => String::new(),
            false => format!(" {} ", r.tags.join(" ")),
        };
        insert_note.execute(params![
            nid,
            r.id,
            mid,
            ts,
            tags,
            values.join(SEPARATOR),
            sort_field,
            checksum(&sort_field)
        ])?;

        let value = |name: &str| r.field(name);
        let mut ords: Vec<usize> = (0..nt.templates.len())
            .filter(|&i| template::shows_a_field(&nt.templates[i].front, value))
            .collect();
        if ords.is_empty() {
            // Anki never keeps a note without cards: it falls back to the first template.
            ords.push(0);
        }
        for ord in ords {
            let cid = card_ids.get(&format!("kurodo:card:{}:{}", r.id, nt.templates[ord].name))?;
            // New cards are shown in kura order.
            insert_card.execute(params![cid, nid, did, ord as i64, ts, position as i64 + 1, card_data])?;
            cards += 1;
        }
    }
    Ok(cards)
}

// ------------------------------------------------------------ schema 11

fn write_col_11(tx: &Transaction, models: &Models, decks: &Decks, ts: i64) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO col VALUES (1, ?1, ?2, ?2, 11, 0, 0, 0, ?3, ?4, ?5, ?6, '{}')",
        params![
            ts,
            ts * 1000,
            col_conf(models.values().next().map(|(id, _)| *id)).to_string(),
            Value::Object(
                models.values().map(|(id, nt)| (id.to_string(), model_json(*id, nt, ts))).collect()
            )
            .to_string(),
            decks_json(decks, ts).to_string(),
            dconf_json(ts).to_string(),
        ],
    )?;
    Ok(())
}

// ------------------------------------------------------------ schema 18

/// Anki's default options group (`DeckConfig.Config`), as Anki 26.09 writes it.
const DEFAULT_DECK_CONFIG: &str = "0A080000803F00002041120400002041221C0000803F0000803F0000803F0000803F0000803F0000803F0000803F481450C8015D00002040656666A63F6D9A99993F7D0000803F8001949D02880101900101980104A80101B00108C0013CAD026666663FC5026666663FE00201";

fn write_col_18(tx: &Transaction, models: &Models, decks: &Decks, ts: i64) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO col VALUES (1, ?1, ?2, ?2, 18, 0, 0, 0, '', '', '', '', '')",
        params![ts, ts * 1000],
    )?;

    let conf = col_conf(models.values().next().map(|(id, _)| *id));
    let mut insert_config = tx.prepare("INSERT INTO config VALUES (?1, 0, ?2, ?3)")?;
    for (key, value) in conf.as_object().expect("an object") {
        insert_config.execute(params![key, ts, value.to_string().into_bytes()])?;
    }

    tx.execute(
        "INSERT INTO deck_config VALUES (?1, 'Default', 0, 0, ?2)",
        params![DEFAULT_CONF, hex(DEFAULT_DECK_CONFIG)],
    )?;
    let normal = Writer::new().message(1, Writer::new().varint(1, DEFAULT_CONF as u64)).finish();
    let mut insert_deck = tx.prepare("INSERT INTO decks VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
    // A kura named "Default" brings its own deck of that name.
    if !decks.contains_key("default") {
        insert_deck.execute(params![DEFAULT_DECK, "Default", 0, 0, Vec::<u8>::new(), normal])?;
    }
    for (id, name) in decks.values() {
        insert_deck.execute(params![id, name.replace("::", SEPARATOR), ts, -1, Vec::<u8>::new(), normal])?;
    }

    let mut insert_notetype = tx.prepare("INSERT INTO notetypes VALUES (?1, ?2, ?3, -1, ?4)")?;
    let mut insert_field = tx.prepare("INSERT INTO fields VALUES (?1, ?2, ?3, ?4)")?;
    let mut insert_template = tx.prepare("INSERT INTO templates VALUES (?1, ?2, ?3, ?4, -1, ?5)")?;
    for (name, (id, nt)) in models {
        insert_notetype.execute(params![id, name, ts, notetype_config(nt)])?;
        for (ord, field) in nt.anki_fields().iter().enumerate() {
            let config = Writer::new()
                .string(3, "Arial")
                .varint(4, 20)
                .varint(9, stable_id(&format!("{}:field:{field}", model_key(name))) as u64)
                .finish();
            insert_field.execute(params![id, ord as i64, field, config])?;
        }
        for (ord, t) in nt.templates.iter().enumerate() {
            let config = Writer::new()
                .string(1, &t.front)
                .string(2, &t.back)
                .varint(8, stable_id(&format!("{}:template:{}", model_key(name), t.name)) as u64)
                .finish();
            insert_template.execute(params![id, ord as i64, t.name, ts, config])?;
        }
    }
    Ok(())
}

/// `Notetype.Config`: CSS, LaTeX wrappers, and the card requirements.
fn notetype_config(nt: &NoteType) -> Vec<u8> {
    let fields = nt.anki_fields();
    let reqs = nt.templates.iter().enumerate().map(|(ord, t)| {
        let used: Vec<u64> = template::referenced_fields(&t.front)
            .into_iter()
            .filter_map(|name| fields.iter().position(|f| f == name))
            .map(|i| i as u64)
            .collect();
        // CardRequirement { card_ord, kind: ANY = 1 / NONE = 0, field_ords }
        let kind = u64::from(!used.is_empty());
        Writer::new().varint(1, ord as u64).varint(2, kind).packed(3, used)
    });
    reqs.fold(Writer::new().string(3, &nt.css).string(5, LATEX_PRE).string(6, LATEX_POST), |config, req| {
        config.message(8, req)
    })
    .finish()
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex digits")).collect()
}

const LATEX_PRE: &str = "\\documentclass[12pt]{article}\n\\special{papersize=3in,5in}\n\\usepackage[utf8]{inputenc}\n\\usepackage{amssymb,amsmath}\n\\pagestyle{empty}\n\\setlength{\\parindent}{0in}\n\\begin{document}\n";
const LATEX_POST: &str = "\\end{document}";

// ------------------------------------------------------------- shared

fn model_key(name: &str) -> String {
    format!("kurodo:notetype:{name}")
}

static HTML_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").expect("tag regex"));

/// A field as Anki sorts and checksums it: tags removed, entities decoded.
fn strip_html(html: &str) -> String {
    let text = HTML_TAG.replace_all(html, "");
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

/// Anki's duplicate checksum: the first 8 hex digits of the SHA-1.
fn checksum(sort_field: &str) -> i64 {
    let digest = sha1_smol::Sha1::from(sort_field).digest().bytes();
    i64::from(u32::from_be_bytes(digest[..4].try_into().expect("4 bytes")))
}

fn model_json(id: i64, nt: &NoteType, ts: i64) -> Value {
    let fields = nt.anki_fields();
    let ord_of = |name: &str| fields.iter().position(|f| f == name);
    let flds: Vec<Value> = fields
        .iter()
        .enumerate()
        .map(|(ord, name)| {
            json!({ "name": name, "ord": ord, "sticky": false, "rtl": false, "font": "Arial", "size": 20, "media": [] })
        })
        .collect();
    let tmpls: Vec<Value> = nt
        .templates
        .iter()
        .enumerate()
        .map(|(ord, t)| {
            json!({ "name": t.name, "ord": ord, "qfmt": t.front, "afmt": t.back, "did": null, "bqfmt": "", "bafmt": "" })
        })
        .collect();
    let req: Vec<Value> = nt
        .templates
        .iter()
        .enumerate()
        .map(|(ord, t)| {
            let used: Vec<usize> =
                template::referenced_fields(&t.front).into_iter().filter_map(ord_of).collect();
            match used.is_empty() {
                true => json!([ord, "none", []]),
                false => json!([ord, "any", used]),
            }
        })
        .collect();
    json!({
        "id": id,
        "name": nt.name,
        "type": 0,
        "mod": ts,
        "usn": -1,
        "sortf": 0,
        "did": DEFAULT_DECK,
        "tmpls": tmpls,
        "flds": flds,
        "css": nt.css,
        "latexPre": LATEX_PRE,
        "latexPost": LATEX_POST,
        "latexsvg": false,
        "req": req,
        "tags": [],
        "vers": [],
    })
}

fn deck_json(id: i64, name: &str, ts: i64) -> Value {
    json!({
        "id": id,
        "name": name,
        "mod": ts,
        "usn": -1,
        "desc": "",
        "dyn": 0,
        "conf": DEFAULT_CONF,
        "collapsed": false,
        "browserCollapsed": false,
        "extendNew": 0,
        "extendRev": 0,
        "newToday": [0, 0],
        "revToday": [0, 0],
        "lrnToday": [0, 0],
        "timeToday": [0, 0],
    })
}

fn decks_json(decks: &Decks, ts: i64) -> Value {
    let default = (DEFAULT_DECK.to_string(), deck_json(DEFAULT_DECK, "Default", ts));
    let ours = decks.values().map(|(id, name)| (id.to_string(), deck_json(*id, name, ts)));
    Value::Object([default].into_iter().chain(ours).collect())
}

fn dconf_json(ts: i64) -> Value {
    json!({ DEFAULT_CONF.to_string(): {
        "id": DEFAULT_CONF,
        "name": "Default",
        "mod": ts,
        "usn": -1,
        "maxTaken": 60,
        "autoplay": true,
        "timer": 0,
        "replayq": true,
        "dyn": false,
        "new": { "bury": false, "delays": [1.0, 10.0], "initialFactor": 2500, "ints": [1, 4, 0], "order": 1, "perDay": 20 },
        "rev": { "bury": false, "ease4": 1.3, "ivlFct": 1.0, "maxIvl": 36500, "perDay": 200, "hardFactor": 1.2 },
        "lapse": { "delays": [10.0], "leechAction": 1, "leechFails": 8, "minInt": 1, "mult": 0.0 },
    }})
}

fn col_conf(first_model: Option<i64>) -> Value {
    json!({
        "activeDecks": [DEFAULT_DECK],
        "curDeck": DEFAULT_DECK,
        "curModel": first_model.map(|id| id.to_string()),
        "newSpread": 0,
        "collapseTime": 1200,
        "timeLim": 0,
        "estTimes": true,
        "dueCounts": true,
        "nextPos": 1,
        "sortType": "noteFld",
        "sortBackwards": false,
        "addToCur": true,
    })
}

const SCHEMA_11: &str = "
CREATE TABLE col (
    id integer PRIMARY KEY, crt integer NOT NULL, mod integer NOT NULL, scm integer NOT NULL,
    ver integer NOT NULL, dty integer NOT NULL, usn integer NOT NULL, ls integer NOT NULL,
    conf text NOT NULL, models text NOT NULL, decks text NOT NULL, dconf text NOT NULL, tags text NOT NULL
);
CREATE TABLE notes (
    id integer PRIMARY KEY, guid text NOT NULL, mid integer NOT NULL, mod integer NOT NULL,
    usn integer NOT NULL, tags text NOT NULL, flds text NOT NULL, sfld integer NOT NULL,
    csum integer NOT NULL, flags integer NOT NULL, data text NOT NULL
);
CREATE TABLE cards (
    id integer PRIMARY KEY, nid integer NOT NULL, did integer NOT NULL, ord integer NOT NULL,
    mod integer NOT NULL, usn integer NOT NULL, type integer NOT NULL, queue integer NOT NULL,
    due integer NOT NULL, ivl integer NOT NULL, factor integer NOT NULL, reps integer NOT NULL,
    lapses integer NOT NULL, left integer NOT NULL, odue integer NOT NULL, odid integer NOT NULL,
    flags integer NOT NULL, data text NOT NULL
);
CREATE TABLE revlog (
    id integer PRIMARY KEY, cid integer NOT NULL, usn integer NOT NULL, ease integer NOT NULL,
    ivl integer NOT NULL, lastIvl integer NOT NULL, factor integer NOT NULL, time integer NOT NULL,
    type integer NOT NULL
);
CREATE TABLE graves (usn integer NOT NULL, oid integer NOT NULL, type integer NOT NULL);
CREATE INDEX ix_notes_usn ON notes (usn);
CREATE INDEX ix_cards_usn ON cards (usn);
CREATE INDEX ix_revlog_usn ON revlog (usn);
CREATE INDEX ix_cards_nid ON cards (nid);
CREATE INDEX ix_cards_sched ON cards (did, queue, due);
CREATE INDEX ix_revlog_cid ON revlog (cid);
CREATE INDEX ix_notes_csum ON notes (csum);
";

/// As Anki 26.09 creates it.
const SCHEMA_18: &str = "
CREATE TABLE col (
    id integer PRIMARY KEY, crt integer NOT NULL, mod integer NOT NULL, scm integer NOT NULL,
    ver integer NOT NULL, dty integer NOT NULL, usn integer NOT NULL, ls integer NOT NULL,
    conf text NOT NULL, models text NOT NULL, decks text NOT NULL, dconf text NOT NULL, tags text NOT NULL
);
CREATE TABLE notes (
    id integer PRIMARY KEY, guid text NOT NULL, mid integer NOT NULL, mod integer NOT NULL,
    usn integer NOT NULL, tags text NOT NULL, flds text NOT NULL, sfld integer NOT NULL,
    csum integer NOT NULL, flags integer NOT NULL, data text NOT NULL
);
CREATE TABLE cards (
    id integer PRIMARY KEY, nid integer NOT NULL, did integer NOT NULL, ord integer NOT NULL,
    mod integer NOT NULL, usn integer NOT NULL, type integer NOT NULL, queue integer NOT NULL,
    due integer NOT NULL, ivl integer NOT NULL, factor integer NOT NULL, reps integer NOT NULL,
    lapses integer NOT NULL, left integer NOT NULL, odue integer NOT NULL, odid integer NOT NULL,
    flags integer NOT NULL, data text NOT NULL
);
CREATE TABLE revlog (
    id integer PRIMARY KEY, cid integer NOT NULL, usn integer NOT NULL, ease integer NOT NULL,
    ivl integer NOT NULL, lastIvl integer NOT NULL, factor integer NOT NULL, time integer NOT NULL,
    type integer NOT NULL
);
CREATE TABLE graves (oid integer NOT NULL, type integer NOT NULL, usn integer NOT NULL, PRIMARY KEY (oid, type)) WITHOUT ROWID;
CREATE TABLE config (KEY text NOT NULL PRIMARY KEY, usn integer NOT NULL, mtime_secs integer NOT NULL, val blob NOT NULL) WITHOUT ROWID;
CREATE TABLE deck_config (
    id integer PRIMARY KEY NOT NULL, name text NOT NULL COLLATE unicase, mtime_secs integer NOT NULL,
    usn integer NOT NULL, config blob NOT NULL
);
CREATE TABLE decks (
    id integer PRIMARY KEY NOT NULL, name text NOT NULL COLLATE unicase, mtime_secs integer NOT NULL,
    usn integer NOT NULL, common blob NOT NULL, kind blob NOT NULL
);
CREATE TABLE notetypes (
    id integer NOT NULL PRIMARY KEY, name text NOT NULL COLLATE unicase, mtime_secs integer NOT NULL,
    usn integer NOT NULL, config blob NOT NULL
);
CREATE TABLE fields (
    ntid integer NOT NULL, ord integer NOT NULL, name text NOT NULL COLLATE unicase, config blob NOT NULL,
    PRIMARY KEY (ntid, ord)
) WITHOUT ROWID;
CREATE TABLE templates (
    ntid integer NOT NULL, ord integer NOT NULL, name text NOT NULL COLLATE unicase, mtime_secs integer NOT NULL,
    usn integer NOT NULL, config blob NOT NULL, PRIMARY KEY (ntid, ord)
) WITHOUT ROWID;
CREATE TABLE tags (
    tag text NOT NULL PRIMARY KEY COLLATE unicase, usn integer NOT NULL, collapsed boolean NOT NULL, config blob NULL
) WITHOUT ROWID;
CREATE INDEX idx_cards_odid ON cards (odid) WHERE odid != 0;
CREATE UNIQUE INDEX idx_decks_name ON decks (name);
CREATE UNIQUE INDEX idx_fields_name_ntid ON fields (name, ntid);
CREATE INDEX idx_graves_pending ON graves (usn);
CREATE INDEX idx_notes_mid ON notes (mid);
CREATE UNIQUE INDEX idx_notetypes_name ON notetypes (name);
CREATE INDEX idx_notetypes_usn ON notetypes (usn);
CREATE UNIQUE INDEX idx_templates_name_ntid ON templates (name, ntid);
CREATE INDEX idx_templates_usn ON templates (usn);
CREATE INDEX ix_cards_nid ON cards (nid);
CREATE INDEX ix_cards_sched ON cards (did, queue, due);
CREATE INDEX ix_cards_usn ON cards (usn);
CREATE INDEX ix_notes_csum ON notes (csum);
CREATE INDEX ix_notes_usn ON notes (usn);
CREATE INDEX ix_revlog_cid ON revlog (cid);
CREATE INDEX ix_revlog_usn ON revlog (usn);
";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture_root;
    use kurodo_core::Kura;

    #[test]
    fn collection_has_what_anki_reads() {
        let kura = Kura::open(&fixture_root()).unwrap();
        let package = crate::build(
            &kura,
            &kura.notes(),
            &crate::Options { timestamp: 1_700_000_000, format: crate::Format::Legacy },
        )
        .unwrap();
        let mut db = Connection::open_in_memory().unwrap();
        db.deserialize_read_exact(rusqlite::MAIN_DB, &package.collection[..], package.collection.len(), true)
            .unwrap();

        let (ver, models, decks): (i64, String, String) = db
            .query_row("SELECT ver, models, decks FROM col", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(ver, 11);
        let models: Value = serde_json::from_str(&models).unwrap();
        let vocab_id = stable_id(&model_key("kurodo test vocab"));
        assert_eq!(models[vocab_id.to_string()]["flds"].as_array().unwrap().last().unwrap()["name"], "ID");
        let decks: Value = serde_json::from_str(&decks).unwrap();
        let names: Vec<&str> =
            decks.as_object().unwrap().values().map(|d| d["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"kurodo-test") && names.contains(&"kurodo-test::Vocab::More"), "{names:?}");

        let (guid, mid, tags, flds, sfld): (String, i64, String, String, String) = db
            .query_row("SELECT guid, mid, tags, flds, sfld FROM notes WHERE guid = '9c1609a499'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap();
        assert_eq!(
            (guid.as_str(), mid, tags.as_str(), sfld.as_str()),
            ("9c1609a499", vocab_id, " test ", "世界")
        );
        assert!(flds.starts_with("世界\x1fせかい\x1f") && flds.ends_with("\x1f9c1609a499"), "{flds:?}");

        let notes: i64 = db.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        let orphans: i64 = db
            .query_row("SELECT count(*) FROM cards WHERE nid NOT IN (SELECT id FROM notes)", [], |r| r.get(0))
            .unwrap();
        assert_eq!((notes, orphans), (6, 0));
    }

    #[test]
    fn schema_18_keeps_settings_in_tables() {
        let kura = Kura::open(&fixture_root()).unwrap();
        let notes: Vec<PackedNote> = kura
            .notes()
            .iter()
            .map(|n| PackedNote {
                rendered: kurodo_core::sync::render(kura.notetype(n), n).unwrap(),
                notetype: kura.notetype(n),
            })
            .collect();
        let (image, cards) = build(&notes, 1_700_000_000, Schema::Latest18).unwrap();
        assert_eq!(cards, 6);
        let mut db = Connection::open_in_memory().unwrap();
        db.create_collation("unicase", |a, b| unicase::UniCase::new(a).cmp(&unicase::UniCase::new(b)))
            .unwrap();
        db.deserialize_read_exact(rusqlite::MAIN_DB, &image[..], image.len(), true).unwrap();

        let ver: i64 = db.query_row("SELECT ver FROM col", [], |r| r.get(0)).unwrap();
        assert_eq!(ver, 18);
        let decks: Vec<String> = db
            .prepare("SELECT name FROM decks ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(decks.contains(&"kurodo-test\x1fVocab\x1fMore".to_owned()), "{decks:?}");
        let fields: Vec<String> = db
            .prepare("SELECT name FROM fields WHERE ntid = ?1 ORDER BY ord")
            .unwrap()
            .query_map([stable_id(&model_key("kurodo test vocab"))], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(fields.last().map(String::as_str), Some("ID"));
        let config: Vec<u8> = db
            .query_row("SELECT config FROM templates WHERE name = 'Recognition'", [], |r| r.get(0))
            .unwrap();
        let config = crate::proto::fields(&config).unwrap();
        assert!(crate::proto::string(&config, 1).unwrap().contains("{{Word}}"));
    }

    #[test]
    fn sort_field_and_checksum_follow_anki() {
        assert_eq!(strip_html("<ruby>世界<rt>せかい</rt></ruby> &amp; x"), "世界せかい & x");
        // sha1("") = da39a3ee…
        assert_eq!(checksum(""), 0xda39a3ee);
    }
}
