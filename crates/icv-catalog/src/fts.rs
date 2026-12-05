//! Full-text search: preparing text for the index and turning what a user
//! typed into a safe FTS5 query.
//!
//! The index uses SQLite's `unicode61` tokenizer, which splits on spaces
//! and punctuation and folds case and diacritics. Chinese and Japanese are
//! written without spaces, so a run of such characters would be one token
//! and a word inside it could not be found. Before text is stored, every
//! such character is therefore set apart as its own token; a query term is
//! prepared the same way and searched as a phrase, which finds the
//! characters next to each other in that order: a substring match.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::sql::parse_strings;

/// Han ideographs, kana and bopomofo: scripts written without spaces.
pub(crate) fn is_unspaced(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30FF}'   // Hiragana, Katakana
        | '\u{3100}'..='\u{312F}' // Bopomofo
        | '\u{31A0}'..='\u{31FF}' // Bopomofo extended, Katakana extensions
        | '\u{3400}'..='\u{4DBF}' // CJK extension A
        | '\u{4E00}'..='\u{9FFF}' // CJK unified ideographs
        | '\u{F900}'..='\u{FAFF}' // CJK compatibility ideographs
        | '\u{FF66}'..='\u{FF9D}' // Half-width Katakana
        | '\u{20000}'..='\u{2FA1F}' // CJK extensions B and later
    )
}

/// Text as stored in the index: unspaced-script characters set apart.
pub(crate) fn index_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if is_unspaced(c) {
            out.push(' ');
            out.push(c);
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

/// Builds an FTS5 query from what a user typed: every whitespace-separated
/// term becomes a quoted phrase with a prefix match, and all terms must
/// match. Nothing the user types is read as FTS5 syntax (`"`, `*`, `:`,
/// `NEAR`, `OR`, parentheses are all just text). `None` when nothing
/// searchable is left.
pub(crate) fn match_query(input: &str) -> Option<String> {
    let mut parts = Vec::new();
    for term in input.split_whitespace() {
        let prepared = index_text(term);
        // Tokens the tokenizer would keep: letters and digits.
        let tokens: Vec<String> = prepared
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect();
        if tokens.is_empty() {
            continue;
        }
        let phrase = tokens.join(" ").replace('"', "\"\"");
        parts.push(format!("\"{phrase}\"*"));
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// Recomputes the index row of one asset from what the catalog holds:
/// title, description, keywords, the master's file name, the names of the
/// albums it is in, every form of its place's names, the text of its
/// annotations, and the names of the people in it.
pub(crate) fn reindex_asset(conn: &Connection, asset: i64) -> Result<()> {
    let row: Option<(
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        i64,
        String,
    )> = conn
        .prepare_cached(
            "SELECT a.title, a.description, a.keywords, m.filename, p.search, a.library_id,
                    a.record_name
             FROM assets a
             LEFT JOIN masters m ON m.library_id = a.library_id AND m.record_name = a.master_record
             LEFT JOIN places p ON p.id = a.place_id
             WHERE a.id = ?1",
        )?
        .query_row([asset], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })
        .optional()?;
    conn.prepare_cached("DELETE FROM assets_fts WHERE rowid = ?1")?
        .execute([asset])?;
    let Some((title, description, keywords, filename, place, library, record)) = row else {
        return Ok(());
    };
    let albums: Option<String> = conn
        .prepare_cached(
            "SELECT group_concat(al.name, ' ') FROM album_members am
             JOIN albums al ON al.library_id = am.library_id AND al.record_name = am.album_record
             WHERE am.library_id = ?1 AND am.asset_record = ?2
               AND al.internal = 0 AND al.name IS NOT NULL",
        )?
        .query_row(params![library, record], |r| r.get(0))?;
    let annotations: Option<String> = conn
        .prepare_cached("SELECT group_concat(text, ' ') FROM annotations WHERE asset_id = ?1")?
        .query_row([asset], |r| r.get(0))?;
    let keywords = parse_strings(keywords.as_deref()).join(" ");
    let mut people = crate::people::names_of(conn, asset)?;
    // An item of a shared album: found by the album's name and by who
    // added it.
    let albums = match crate::shared_albums::search_text(conn, library, asset)? {
        None => albums,
        Some((album, contributor)) => {
            if let Some(c) = contributor {
                people = if people.is_empty() {
                    c
                } else {
                    format!("{people} {c}")
                };
            }
            album.or(albums)
        }
    };
    let prep = |s: Option<&str>| s.map(index_text).unwrap_or_default();
    conn.prepare_cached(
        "INSERT INTO assets_fts (rowid, title, description, keywords, filename, albums, places,
                                 annotations, people)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?
    .execute(params![
        asset,
        prep(title.as_deref()),
        prep(description.as_deref()),
        index_text(&keywords),
        prep(filename.as_deref()),
        prep(albums.as_deref()),
        prep(place.as_deref()),
        prep(annotations.as_deref()),
        index_text(&people),
    ])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_apart_unspaced_scripts() {
        // "Taipei 101" written with two Han characters before the digits.
        let text = "\u{53f0}\u{5317}101 trip";
        assert_eq!(index_text(text), " \u{53f0}  \u{5317} 101 trip");
    }

    #[test]
    fn quotes_every_term() {
        assert_eq!(
            match_query("boat harbour").unwrap(),
            "\"boat\"* \"harbour\"*"
        );
        assert_eq!(
            match_query("\u{53f0}\u{5317}").unwrap(),
            "\"\u{53f0} \u{5317}\"*"
        );
        // Syntax is just text.
        assert_eq!(
            match_query("title:x NEAR(a b) \"q* OR -z").unwrap(),
            "\"title x\"* \"NEAR a\"* \"b\"* \"q\"* \"OR\"* \"z\"*"
        );
        assert_eq!(match_query("  \"*:() "), None);
        assert_eq!(match_query(""), None);
    }
}
