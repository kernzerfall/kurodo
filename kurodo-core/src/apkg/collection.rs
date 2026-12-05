//! `collection.anki2`: Anki's legacy collection (schema 11), built in an
//! in-memory SQLite database and returned as bytes.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::{ApkgError, Ids, Options, PackedNote, decks_with_parents, template};
use crate::kura::NoteType;

/// Separates field values in `notes.flds`.
const FIELD_SEPARATOR: &str = "\x1f";
/// The collection's built-in deck and options group.
const DEFAULT_DECK: i64 = 1;
const DEFAULT_CONF: i64 = 1;

/// The collection image, and how many cards it holds.
pub fn build(notes: &[PackedNote], options: &Options) -> Result<(Vec<u8>, usize), ApkgError> {
    let ts = options.timestamp;
    let mut db = Connection::open_in_memory()?;
    db.execute_batch(SCHEMA)?;

    let mut models = BTreeMap::new();
    for note in notes {
        models.entry(note.notetype.name.as_str()).or_insert(note.notetype);
    }
    let mut model_ids = Ids::new("note type");
    let models: BTreeMap<&str, (i64, &NoteType)> = models
        .into_iter()
        .map(|(name, nt)| Ok((name, (model_ids.get(&model_key(name))?, nt))))
        .collect::<Result<_, ApkgError>>()?;

    // Anki ignores case in deck names: one deck per lower-cased name.
    let mut decks: BTreeMap<String, String> = BTreeMap::new();
    for deck in decks_with_parents(notes.iter().map(|n| n.rendered.deck.as_str())) {
        decks.entry(deck.to_lowercase()).or_insert(deck);
    }
    let mut deck_ids = Ids::new("deck");
    let decks: BTreeMap<String, (i64, String)> = decks
        .into_iter()
        .map(|(key, name)| Ok((key.clone(), (deck_ids.get(&format!("kurodo:deck:{key}"))?, name))))
        .collect::<Result<_, ApkgError>>()?;

    let tx = db.transaction()?;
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
            decks_json(&decks, ts).to_string(),
            dconf_json(ts).to_string(),
        ],
    )?;

    let mut note_ids = Ids::new("note");
    let mut card_ids = Ids::new("card");
    let mut cards = 0;
    {
        let mut insert_note =
            tx.prepare("INSERT INTO notes VALUES (?1, ?2, ?3, ?4, -1, ?5, ?6, ?7, ?8, 0, '')")?;
        let mut insert_card = tx.prepare(
            "INSERT INTO cards VALUES (?1, ?2, ?3, ?4, ?5, -1, 0, 0, ?6, 0, 0, 0, 0, 0, 0, 0, 0, '')",
        )?;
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
                values.join(FIELD_SEPARATOR),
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
                insert_card.execute(params![cid, nid, did, ord as i64, ts, position as i64 + 1])?;
                cards += 1;
            }
        }
    }
    tx.commit()?;
    let image = db.serialize(rusqlite::MAIN_DB)?.to_vec();
    Ok((image, cards))
}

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
        "latexPre": "\\documentclass[12pt]{article}\n\\special{papersize=3in,5in}\n\\usepackage[utf8]{inputenc}\n\\usepackage{amssymb,amsmath}\n\\pagestyle{empty}\n\\setlength{\\parindent}{0in}\n\\begin{document}\n",
        "latexPost": "\\end{document}",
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

fn decks_json(decks: &BTreeMap<String, (i64, String)>, ts: i64) -> Value {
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

const SCHEMA: &str = "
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

#[cfg(test)]
mod tests {
    use super::super::stable_id;
    use super::*;
    use crate::Kura;
    use crate::kura::fixture_root;

    #[test]
    fn collection_has_what_anki_reads() {
        let kura = Kura::open(&fixture_root()).unwrap();
        let package =
            super::super::build(&kura, &kura.notes(), &Options { timestamp: 1_700_000_000 }).unwrap();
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
    fn sort_field_and_checksum_follow_anki() {
        assert_eq!(strip_html("<ruby>世界<rt>せかい</rt></ruby> &amp; x"), "世界せかい & x");
        // sha1("") = da39a3ee…
        assert_eq!(checksum(""), 0xda39a3ee);
    }
}
