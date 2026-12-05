//! Pitch graphs: a field like `Pitch "LHHH"` drawn as a line graph above
//! the reading it belongs to.
//!
//! The pattern has one `L` (low) or `H` (high) per mora of the reading,
//! plus one more for the particle that would follow (so n morae → n+1
//! points); `-` and spaces may separate them (`L-H-H-H`). The extra point
//! is drawn as an open circle.
//!
//! ```text
//!       ●             Pitch "LHL" over はし (橋, bridge):
//!     ╱   ╲           は low, し high, the particle after it low again
//!   ●       ○
//!   は  し
//! ```
//!
//! Kana are split into morae: small ゃゅょぁぃぅぇぉゎ (and katakana) join
//! the kana before them, while ん, っ and ー count on their own. Any other
//! character is one unit, and whitespace is ignored.
//!
//! The field is enabled with `Pitch pitch-of="Reading"` in `notetype.kdl`.
//! Its rendered HTML is a self-contained `<svg class="pitch">` with the
//! reading's morae under the dots, so templates show `{{Pitch}}` instead of
//! the reading when it is set. Colours follow the text colour
//! (`currentColor`); the parts carry classes (`pitch-line`, `pitch-dot`,
//! `pitch-next`, `pitch-mora`) for styling.

/// A pitch pattern that can't be drawn over its reading.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PitchError {
    #[error("pitch pattern {pattern:?}: {found:?} is not L or H")]
    NotLOrH { pattern: String, found: char },
    #[error("pitch pattern {pattern:?} needs a reading to draw over")]
    NoReading { pattern: String },
    #[error(
        "pitch pattern {pattern:?} has {points} points, but {reading:?} has {} morae ({}), \
         so it needs {}: one per mora plus one for the particle after it",
        morae.len(),
        morae.join("·"),
        morae.len() + 1
    )]
    WrongLength { pattern: String, reading: String, points: usize, morae: Vec<String> },
}

type Result<T> = std::result::Result<T, PitchError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Low,
    High,
}

/// `"L-H-H-L"` → levels. Separators (`-`, whitespace) are optional.
pub fn parse(pattern: &str) -> Result<Vec<Level>> {
    pattern
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .map(|c| match c.to_ascii_uppercase() {
            'L' => Ok(Level::Low),
            'H' => Ok(Level::High),
            other => Err(PitchError::NotLOrH { pattern: pattern.to_owned(), found: other }),
        })
        .collect()
}

/// Small kana that form one mora with the kana before them.
const JOINING: &str = "ゃゅょぁぃぅぇぉゎャュョァィゥェォヮ";

/// `"きょうしつ"` → `["きょ", "う", "し", "つ"]`.
pub fn morae(text: &str) -> Vec<String> {
    text.chars().filter(|c| !c.is_whitespace()).fold(Vec::new(), |mut morae: Vec<String>, c| {
        match morae.last_mut() {
            Some(last) if JOINING.contains(c) => last.push(c),
            _ => morae.push(c.to_string()),
        }
        morae
    })
}

/// Parses `pattern` and checks it has one point per mora of `reading`
/// plus one for the following particle.
pub fn levels_for(pattern: &str, reading: &str) -> Result<(Vec<Level>, Vec<String>)> {
    let levels = parse(pattern)?;
    let morae = morae(reading);
    if morae.is_empty() {
        return Err(PitchError::NoReading { pattern: pattern.to_owned() });
    }
    if levels.len() != morae.len() + 1 {
        return Err(PitchError::WrongLength {
            pattern: pattern.to_owned(),
            reading: reading.to_owned(),
            points: levels.len(),
            morae,
        });
    }
    Ok((levels, morae))
}

// Geometry, in SVG units. FONT units = 1em, so the graph scales with the
// surrounding font size.
const FONT: f64 = 20.0;
const STEP: f64 = 22.0; // width of a one-kana mora (and of the particle)
const EXTRA: f64 = 12.0; // added per small kana (きょ, ファ)
const HIGH_Y: f64 = 5.0;
const LOW_Y: f64 = 19.0;
const RADIUS: f64 = 3.0;
const TEXT_Y: f64 = 44.0; // baseline of the morae
const HEIGHT: f64 = 50.0;

/// The pitch graph over `reading` as inline SVG. An empty pattern gives an
/// empty string (the field is optional).
pub fn to_svg(pattern: &str, reading: &str) -> Result<String> {
    if pattern.trim().is_empty() {
        return Ok(String::new());
    }
    let (levels, morae) = levels_for(pattern, reading)?;
    // Slot widths: one per mora, then the particle; dots sit in the middle.
    let widths: Vec<f64> =
        morae.iter().map(|m| STEP + EXTRA * (m.chars().count() - 1) as f64).chain([STEP]).collect();
    let centers: Vec<f64> = widths
        .iter()
        .scan(0.0, |left, w| {
            let center = *left + w / 2.0;
            *left += w;
            Some(center)
        })
        .collect();
    let point = |i: usize| {
        let y = match levels[i] {
            Level::High => HIGH_Y,
            Level::Low => LOW_Y,
        };
        (centers[i], y)
    };
    let last = levels.len() - 1;

    // The line runs through every point but stops at the open circle's edge.
    let (ax, ay) = point(last - 1);
    let (bx, by) = point(last);
    let length = (bx - ax).hypot(by - ay);
    let end = (bx - (bx - ax) / length * RADIUS, by - (by - ay) / length * RADIUS);
    let line: Vec<String> =
        (0..last).map(point).chain([end]).map(|(x, y)| format!("{},{}", num(x), num(y))).collect();

    let dots = (0..last).map(|i| {
        let (x, y) = point(i);
        format!(
            r#"<circle class="pitch-dot" cx="{}" cy="{}" r="{RADIUS}" fill="currentColor"/>"#,
            num(x),
            num(y)
        )
    });
    let next = format!(
        r#"<circle class="pitch-next" cx="{}" cy="{}" r="{RADIUS}" fill="none" stroke="currentColor" stroke-width="1.2"/>"#,
        num(bx),
        num(by)
    );
    let text = morae.iter().enumerate().map(|(i, mora)| {
        let x = point(i).0;
        // きょ, ファ, …: the small kana is narrow, so fit both into the slot.
        let fit = match mora.chars().count() {
            1 => String::new(),
            _ => format!(r#" textLength="{}" lengthAdjust="spacingAndGlyphs""#, num(widths[i] - 2.0)),
        };
        format!(
            r#"<text class="pitch-mora" x="{}" y="{TEXT_Y}" font-size="{FONT}" text-anchor="middle"{fit} fill="currentColor">{}</text>"#,
            num(x),
            escape(mora)
        )
    });

    let width: f64 = widths.iter().sum();
    let parts: String = [format!(
        r#"<polyline class="pitch-line" points="{}" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
        line.join(" ")
    )]
    .into_iter()
    .chain(dots)
    .chain([next])
    .chain(text)
    .collect();
    Ok(format!(
        r#"<svg class="pitch" viewBox="0 0 {} {HEIGHT}" style="width:{}em;height:{}em" role="img" aria-label="{}">{parts}</svg>"#,
        num(width),
        num(width / FONT),
        num(HEIGHT / FONT),
        escape(&format!("{} {}", morae.concat(), label(&levels))),
    ))
}

/// `LHHL`: the pattern in canonical form, for the SVG's text alternative.
fn label(levels: &[Level]) -> String {
    levels.iter().map(|l| if *l == Level::High { 'H' } else { 'L' }).collect()
}

/// Numbers without needless decimals: `11`, `5.5`, `63.88`.
fn num(x: f64) -> String {
    let rounded = (x * 100.0).round() / 100.0;
    format!("{rounded}")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_kana_into_morae() {
        assert_eq!(morae("きょうしつ"), ["きょ", "う", "し", "つ"]);
        assert_eq!(morae("がっこう"), ["が", "っ", "こ", "う"]);
        assert_eq!(morae("コーヒー"), ["コ", "ー", "ヒ", "ー"]);
        assert_eq!(morae("しんぶん"), ["し", "ん", "ぶ", "ん"]);
        assert_eq!(morae("ファ イル"), ["ファ", "イ", "ル"]);
    }

    #[test]
    fn parses_patterns_with_or_without_dashes() {
        use Level::*;
        assert_eq!(parse("LHHL").unwrap(), [Low, High, High, Low]);
        assert_eq!(parse("l-h-h-l").unwrap(), [Low, High, High, Low]);
        assert!(parse("LMH").is_err());
    }

    #[test]
    fn needs_one_point_per_mora_plus_one() {
        assert!(levels_for("LHL", "はし").is_ok());
        let err = levels_for("LH", "はし").unwrap_err().to_string();
        assert!(err.contains("2 morae (は·し)") && err.contains("needs 3"), "{err}");
        assert!(levels_for("LH", "").is_err());
    }

    #[test]
    fn draws_dots_line_and_an_open_circle_for_the_particle() {
        let svg = to_svg("LHL", "はし").unwrap();
        assert!(
            svg.starts_with(r#"<svg class="pitch" viewBox="0 0 66 50" style="width:3.3em;height:2.5em""#)
        );
        assert_eq!(svg.matches(r#"class="pitch-dot""#).count(), 2);
        assert_eq!(svg.matches(r#"class="pitch-next""#).count(), 1);
        assert!(svg.contains(r#"points="11,19 33,5 52.47,17.39""#), "{svg}");
        assert!(svg.contains(">は</text>") && svg.contains(">し</text>"));
        assert_eq!(to_svg("  ", "はし").unwrap(), "");

        let wide = to_svg("LHHHH", "きょうしつ").unwrap();
        assert!(wide.contains(r#"viewBox="0 0 122 50""#), "{wide}");
        assert!(
            wide.contains(r#"x="17" y="44" font-size="20" text-anchor="middle" textLength="32""#),
            "{wide}"
        );
    }
}
