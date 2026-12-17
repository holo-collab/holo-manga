//! Lightweight, zero-dependency in-memory full-text search for Library & Private Vault.
//!
//! Designed for tiny memory footprint and sub-millisecond keystroke filtering:
//! - Stores all normalized fields in a single contiguous `String` arena plus a flat
//!   `Vec<DocEntry>` (48 bytes per title, built lazily on first non-empty query).
//! - Normalizes full Unicode case, common Latin diacritics (`é` -> `e`, `ō` -> `o`),
//!   apostrophes (`Natsume's` -> `natsumes`), and punctuation (`Re:Zero` -> `re zero`).
//! - Supports multi-word AND matching across title, author, artist, genres/tags,
//!   source name, and description; quoted exact phrases (`"book of friends"`);
//!   exclusions (`-harem`, `-"slice of life"`); field prefixes (`title:`, `author:`,
//!   `artist:`, `genre:`/`tag:`, `source:`, `desc:`); and lightweight typo tolerance
//!   (Damerau-Levenshtein edit distance 1-2 on structured fields).
//! - Ranks matches by field relevance while breaking ties with the user's `LibrarySort`.

use crate::model::MangaItem;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchField {
    Any,
    Title,
    Author,
    Artist,
    Genre,
    Source,
    Description,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryTerm {
    pub field: SearchField,
    pub text: String,
    pub exact_phrase: bool,
    pub negated: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedQuery {
    pub terms: Vec<QueryTerm>,
    /// Full normalized positive query text for whole-title relevance boost.
    pub full_positive: String,
}

impl ParsedQuery {
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Span {
    start: u32,
    len: u32,
}

impl Span {
    fn slice<'a>(&self, arena: &'a str) -> &'a str {
        let s = self.start as usize;
        let e = s + self.len as usize;
        &arena[s..e]
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct DocEntry {
    title: Span,
    author: Span,
    artist: Span,
    genre: Span,
    source: Span,
    description: Span,
}

/// Compact arena-backed full-text index for a snapshot of library titles.
#[derive(Clone, Debug, Default)]
pub struct LibrarySearchIndex {
    arena: String,
    docs: Vec<DocEntry>,
}

impl LibrarySearchIndex {
    pub fn build<F>(items: &[MangaItem], mut source_name: F) -> Self
    where
        F: FnMut(i64) -> String,
    {
        let est_bytes: usize = items
            .iter()
            .map(|m| m.title.len() + m.author.len() + m.artist.len() + m.genre.len() + m.description.len() + 24)
            .sum();
        let mut arena = String::with_capacity(est_bytes);
        let mut docs = Vec::with_capacity(items.len());
        for m in items {
            let src = source_name(m.source_id);
            let title = push_norm(&mut arena, &m.title);
            let author = push_norm(&mut arena, &m.author);
            let artist = push_norm(&mut arena, &m.artist);
            let genre = push_norm(&mut arena, &m.genre);
            let source = push_norm(&mut arena, &src);
            let description = push_norm(&mut arena, &m.description);
            docs.push(DocEntry { title, author, artist, genre, source, description });
        }
        Self { arena, docs }
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    /// Scores document `idx` against `query`. Returns `None` if it does not match.
    pub fn score(&self, idx: usize, query: &ParsedQuery) -> Option<u32> {
        let doc = self.docs.get(idx)?;
        if query.terms.is_empty() {
            return Some(0);
        }
        let mut total = 0u32;
        let mut had_positive = false;
        for term in &query.terms {
            if term.negated {
                if self.matches_term(doc, term, false).is_some() {
                    return None;
                }
            } else {
                had_positive = true;
                let s = self.matches_term(doc, term, !term.exact_phrase)?;
                total = total.saturating_add(s);
            }
        }
        if !had_positive {
            // Pure exclusion query (e.g. `-harem`): match everything not excluded equally.
            return Some(1);
        }
        // Whole-query bonus against title so exact multi-word title queries rank #1.
        if !query.full_positive.is_empty() {
            let title = doc.title.slice(&self.arena);
            if title == query.full_positive {
                total = total.saturating_add(150);
            } else if title.starts_with(&query.full_positive) {
                total = total.saturating_add(80);
            } else if title.contains(&query.full_positive) {
                total = total.saturating_add(40);
            }
        }
        Some(total)
    }

    fn matches_term(&self, doc: &DocEntry, term: &QueryTerm, allow_fuzzy: bool) -> Option<u32> {
        let needle = term.text.as_str();
        if needle.is_empty() {
            return Some(0);
        }
        let title = doc.title.slice(&self.arena);
        let author = doc.author.slice(&self.arena);
        let artist = doc.artist.slice(&self.arena);
        let genre = doc.genre.slice(&self.arena);
        let source = doc.source.slice(&self.arena);
        let desc = doc.description.slice(&self.arena);

        let score_exact = match term.field {
            SearchField::Title => score_structured(title, needle, 120, 95, 85, 70, 55),
            SearchField::Author => score_structured(author, needle, 64, 54, 48, 40, 32)
                .max(score_structured(artist, needle, 64, 54, 48, 40, 32)),
            SearchField::Artist => score_structured(artist, needle, 64, 54, 48, 40, 32),
            SearchField::Genre => score_structured(genre, needle, 60, 50, 44, 36, 28),
            SearchField::Source => score_structured(source, needle, 54, 44, 38, 30, 22),
            SearchField::Description => score_desc(desc, needle),
            SearchField::Any => {
                let mut best = score_structured(title, needle, 120, 95, 85, 70, 55);
                best = best.max(score_structured(author, needle, 64, 54, 48, 40, 32));
                best = best.max(score_structured(artist, needle, 64, 54, 48, 40, 32));
                best = best.max(score_structured(genre, needle, 60, 50, 44, 36, 28));
                best = best.max(score_structured(source, needle, 54, 44, 38, 30, 22));
                best = best.max(score_desc(desc, needle));
                best
            }
        };
        if score_exact > 0 {
            return Some(score_exact);
        }
        // Lightweight typo fallback on structured fields (never on long descriptions or negated/quoted terms).
        if allow_fuzzy && !needle.contains(' ') {
            let nchars = needle.chars().count();
            if nchars >= 4 {
                let max_ed = if nchars >= 8 { 2 } else { 1 };
                let fuzzy_best = match term.field {
                    SearchField::Title => fuzzy_field(title, needle, max_ed, 22, 12),
                    SearchField::Author => fuzzy_field(author, needle, max_ed, 16, 8)
                        .max(fuzzy_field(artist, needle, max_ed, 16, 8)),
                    SearchField::Artist => fuzzy_field(artist, needle, max_ed, 16, 8),
                    SearchField::Genre => fuzzy_field(genre, needle, max_ed, 16, 8),
                    SearchField::Source => fuzzy_field(source, needle, max_ed, 14, 8),
                    SearchField::Description => 0,
                    SearchField::Any => fuzzy_field(title, needle, max_ed, 22, 12)
                        .max(fuzzy_field(author, needle, max_ed, 16, 8))
                        .max(fuzzy_field(artist, needle, max_ed, 16, 8))
                        .max(fuzzy_field(genre, needle, max_ed, 16, 8))
                        .max(fuzzy_field(source, needle, max_ed, 14, 8)),
                };
                if fuzzy_best > 0 {
                    return Some(fuzzy_best);
                }
            }
        }
        None
    }
}

fn push_norm(arena: &mut String, text: &str) -> Span {
    let start = arena.len() as u32;
    normalize_into(text, arena);
    let len = (arena.len() as u32) - start;
    Span { start, len }
}

/// Normalizes text for full-text search: Unicode lowercase, Latin diacritic folding,
/// apostrophe elision inside words, punctuation -> single space.
pub fn normalize_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    normalize_into(s, &mut out);
    out
}

fn normalize_into(s: &str, out: &mut String) {
    let start_len = out.len();
    let mut prev_space = true;
    for ch in s.chars() {
        // Elide apostrophes (`Natsume's` -> `natsumes`) so both `natsume` and `natsumes` match.
        if matches!(ch, '\'' | '\u{2019}' | '\u{2018}' | '`') {
            continue;
        }
        if ch == '\u{00D7}' {
            // `SPY×FAMILY` -> `spy x family`
            if !prev_space {
                out.push(' ');
            }
            out.push('x');
            out.push(' ');
            prev_space = true;
            continue;
        }
        if let Some(folded) = fold_latin(ch) {
            out.push(folded);
            prev_space = false;
            continue;
        }
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                if let Some(folded) = fold_latin(lc) {
                    out.push(folded);
                } else {
                    out.push(lc);
                }
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.len() > start_len && out.ends_with(' ') {
        out.pop();
    }
}

fn fold_latin(ch: char) -> Option<char> {
    Some(match ch {
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' | 'Ă' | 'Ą'
        | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě'
        | 'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'Ì' | 'Í' | 'Î' | 'Ï' | 'Ī' | 'Ĭ' | 'Į' | 'İ'
        | 'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' | 'Ŏ' | 'Ő'
        | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų'
        | 'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' | 'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'Ñ' | 'Ń' | 'Ņ' | 'Ň' | 'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'Ý' | 'Ÿ' | 'ý' | 'ÿ' => 'y',
        'Ś' | 'Ŝ' | 'Ş' | 'Š' | 'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'Ź' | 'Ż' | 'Ž' | 'ź' | 'ż' | 'ž' => 'z',
        'Ł' | 'ł' => 'l',
        _ => return None,
    })
}

fn parse_field_prefix(raw: &str) -> Option<(SearchField, &str)> {
    let (prefix, rest) = raw.split_once(':')?;
    if rest.is_empty() {
        return None;
    }
    let field = match prefix.to_ascii_lowercase().as_str() {
        "title" | "t" => SearchField::Title,
        "author" | "a" => SearchField::Author,
        "artist" => SearchField::Artist,
        "genre" | "tag" | "g" => SearchField::Genre,
        "source" | "src" | "s" => SearchField::Source,
        "desc" | "description" | "d" => SearchField::Description,
        _ => return None,
    };
    Some((field, rest))
}

/// Parses a library search string into structured positive/negated full-text terms.
pub fn parse_query(raw: &str) -> ParsedQuery {
    let mut terms = Vec::new();
    let mut positive_parts = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let mut negated = false;
        if bytes[i] == b'-' && i + 1 < bytes.len() && !bytes[i + 1].is_ascii_whitespace() {
            negated = true;
            i += 1;
        }
        let mut field = SearchField::Any;
        // Check for optional `field:` prefix before either a quote or a bare word.
        let rest_slice = &raw[i..];
        if let Some(colon) = rest_slice.find(':') {
            let prefix = &rest_slice[..colon];
            if !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_alphabetic()) {
                if let Some((f, _)) = parse_field_prefix(&rest_slice[..=(colon + 1).min(rest_slice.len() - 1)]) {
                    if colon + 1 < rest_slice.len() && !rest_slice.as_bytes()[colon + 1].is_ascii_whitespace() {
                        field = f;
                        i += colon + 1;
                    }
                }
            }
        }
        if i < bytes.len() && bytes[i] == b'"' {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let phrase = normalize_text(&raw[start..i]);
            if i < bytes.len() && bytes[i] == b'"' {
                i += 1;
            }
            if !phrase.is_empty() {
                if !negated && field == SearchField::Any {
                    positive_parts.push(phrase.clone());
                }
                terms.push(QueryTerm { field, text: phrase, exact_phrase: true, negated });
            }
        } else {
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let norm = normalize_text(&raw[start..i]);
            if norm.is_empty() {
                continue;
            }
            // Split punctuation-separated compounds like `Re:Zero` or `sci-fi` into individual
            // positive tokens so both `sci-fi` and `sci fi` match cleanly, while negated tokens
            // stay grouped (e.g. `-sci-fi` excludes `"sci fi"`).
            if negated {
                terms.push(QueryTerm { field, text: norm, exact_phrase: false, negated: true });
            } else {
                for tok in norm.split_whitespace() {
                    if field == SearchField::Any {
                        positive_parts.push(tok.to_string());
                    }
                    terms.push(QueryTerm { field, text: tok.to_string(), exact_phrase: false, negated: false });
                }
            }
        }
    }
    ParsedQuery { terms, full_positive: positive_parts.join(" ") }
}

fn score_structured(field: &str, needle: &str, exact: u32, starts: u32, word_exact: u32, word_prefix: u32, substr: u32) -> u32 {
    if field.is_empty() || needle.is_empty() {
        return 0;
    }
    if field == needle {
        return exact;
    }
    if field.starts_with(needle) {
        return starts;
    }
    if !needle.contains(' ') {
        let mut best = 0u32;
        for w in field.split(' ') {
            if w == needle {
                return word_exact;
            }
            if w.starts_with(needle) {
                best = best.max(word_prefix);
            }
        }
        if best > 0 {
            return best;
        }
    }
    if field.contains(needle) {
        return substr;
    }
    0
}

fn score_desc(desc: &str, needle: &str) -> u32 {
    if desc.is_empty() || needle.is_empty() {
        return 0;
    }
    let Some(pos) = desc.find(needle) else {
        return 0;
    };
    let at_word_start = pos == 0 || desc.as_bytes()[pos - 1] == b' ';
    if at_word_start { 22 } else { 14 }
}

fn fuzzy_field(field: &str, needle: &str, max_ed: u8, score1: u32, score2: u32) -> u32 {
    if field.is_empty() {
        return 0;
    }
    let mut best = 0u32;
    for tok in field.split(' ') {
        let mut dist = damerau_levenshtein_bounded(tok, needle, max_ed);
        if dist.is_none() && tok.len() > 4 {
            if let Some(stem) = tok.strip_suffix('s') {
                dist = damerau_levenshtein_bounded(stem, needle, max_ed);
            }
        }
        if let Some(d) = dist {
            let s = if d <= 1 { score1 } else { score2 };
            if s > best {
                best = s;
                if d <= 1 {
                    return best;
                }
            }
        }
    }
    best
}

/// Optimal String Alignment (Damerau-Levenshtein) distance with stack buffers and early exit.
/// Returns `Some(dist)` if `dist <= max_ed`, otherwise `None`.
fn damerau_levenshtein_bounded(a: &str, b: &str, max_ed: u8) -> Option<u8> {
    let mut av = ['\0'; 48];
    let mut bv = ['\0'; 48];
    let mut alen = 0usize;
    for c in a.chars() {
        if alen >= 48 {
            return None;
        }
        av[alen] = c;
        alen += 1;
    }
    let mut blen = 0usize;
    for c in b.chars() {
        if blen >= 48 {
            return None;
        }
        bv[blen] = c;
        blen += 1;
    }
    if alen == 0 || blen == 0 || alen.abs_diff(blen) > max_ed as usize {
        return None;
    }
    // Require first char or second char to match for 1-edit short words to avoid noisy false hits.
    if max_ed == 1 && alen <= 5 && blen <= 5 && av[0] != bv[0] && av.get(1) != bv.get(1) && av[0] != bv[1] && av[1] != bv[0] {
        return None;
    }
    let mut prev2 = [0u8; 49];
    let mut prev1 = [0u8; 49];
    let mut curr = [0u8; 49];
    for j in 0..=blen {
        prev1[j] = j as u8;
    }
    for i in 1..=alen {
        curr[0] = i as u8;
        let mut row_min = curr[0];
        for j in 1..=blen {
            let cost = u8::from(av[i - 1] != bv[j - 1]);
            let mut v = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && av[i - 1] == bv[j - 2] && av[i - 2] == bv[j - 1] {
                v = v.min(prev2[j - 2] + 1);
            }
            curr[j] = v;
            row_min = row_min.min(v);
        }
        if row_min > max_ed {
            return None;
        }
        prev2[..=blen].copy_from_slice(&prev1[..=blen]);
        prev1[..=blen].copy_from_slice(&curr[..=blen]);
    }
    let dist = prev1[blen];
    (dist <= max_ed).then_some(dist)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(id: i64, source_id: i64, title: &str, author: &str, genre: &str, desc: &str) -> MangaItem {
        MangaItem {
            id,
            source_id,
            url: format!("/{id}"),
            title: title.into(),
            author: author.into(),
            genre: genre.into(),
            description: desc.into(),
            in_library: true,
            ..Default::default()
        }
    }

    fn search_titles(items: &[MangaItem], query: &str) -> Vec<String> {
        let idx = LibrarySearchIndex::build(items, |sid| match sid {
            1 => "MangaDex".into(),
            2 => "Bato.to".into(),
            _ => "AnimePahe".into(),
        });
        let parsed = parse_query(query);
        let mut scored: Vec<(u32, usize)> = (0..items.len())
            .filter_map(|i| idx.score(i, &parsed).map(|s| (s, i)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| items[a.1].title.cmp(&items[b.1].title)));
        scored.into_iter().map(|(_, i)| items[i].title.clone()).collect()
    }

    #[test]
    fn multi_word_cross_field_and_relevance_ranking() {
        let items = vec![
            mk(1, 1, "Alpha Chronicles", "Someone", "Action", "A story about a witch in the woods."),
            mk(2, 1, "The World's Strongest Witch", "Author A", "Fantasy, Comedy", "Powerful magic."),
            mk(3, 2, "Natsume's Book of Friends", "Yuki Midorikawa", "Slice of Life, Supernatural", "Spirits and yokai."),
            mk(4, 2, "Re:Zero - Starting Life in Another World", "Tappei Nagatsuki", "Isekai, Fantasy, Drama", "Return by death."),
            mk(5, 3, "Frieren: Beyond Journey's End", "Kanehito Yamada", "Fantasy, Adventure", "An elf mage travels."),
            mk(6, 1, "Pokémon Adventures", "Hidenori Kusaka", "Shōnen, Adventure", "Catching monsters."),
            mk(7, 1, "SPY×FAMILY", "Tatsuya Endo", "Action, Comedy", "A spy builds a fake family."),
        ];

        // Relevance: title match ranks above description match.
        assert_eq!(
            search_titles(&items, "witch"),
            vec!["The World's Strongest Witch", "Alpha Chronicles"]
        );

        // Multi-word cross-field: author + genre, title + synopsis.
        assert_eq!(search_titles(&items, "fantasy yamada"), vec!["Frieren: Beyond Journey's End"]);
        assert_eq!(search_titles(&items, "natsume spirits"), vec!["Natsume's Book of Friends"]);

        // Punctuation, apostrophe, diacritic, and × normalization.
        assert_eq!(search_titles(&items, "natsumes book"), vec!["Natsume's Book of Friends"]);
        assert_eq!(search_titles(&items, "re zero"), vec!["Re:Zero - Starting Life in Another World"]);
        assert_eq!(search_titles(&items, "pokemon shonen"), vec!["Pokémon Adventures"]);
        assert_eq!(search_titles(&items, "spy x family"), vec!["SPY×FAMILY"]);

        // Source name search and field prefixes.
        assert_eq!(search_titles(&items, "source:bato"), vec!["Natsume's Book of Friends", "Re:Zero - Starting Life in Another World"]);
        assert_eq!(search_titles(&items, "genre:fantasy -comedy"), vec!["Frieren: Beyond Journey's End", "Re:Zero - Starting Life in Another World"]);

        // Quoted exact phrase.
        assert_eq!(search_titles(&items, "\"book of friends\""), vec!["Natsume's Book of Friends"]);
        assert!(search_titles(&items, "\"friends of book\"").is_empty());

        // Lightweight typo tolerance (transposition & missing char).
        assert_eq!(search_titles(&items, "freiren"), vec!["Frieren: Beyond Journey's End"]);
        assert_eq!(search_titles(&items, "natsme"), vec!["Natsume's Book of Friends"]);

        // Pure exclusion query.
        let no_comedy = search_titles(&items, "-comedy");
        assert!(!no_comedy.contains(&"SPY×FAMILY".to_string()));
        assert!(!no_comedy.contains(&"The World's Strongest Witch".to_string()));
        assert_eq!(no_comedy.len(), 5);
    }

    #[test]
    fn app_state_visible_library_uses_full_text_search_and_relevance() {
        let db = crate::db::MangaDb::open_in_memory().unwrap();
        for (sid, url, title, author, genre, desc) in [
            (10, "/a", "Alpha Tale", "Someone", "Action", "A witch lives here."),
            (10, "/b", "Strongest Witch", "Yuki", "Fantasy, Comedy", "Great magic."),
            (20, "/c", "Natsume's Book of Friends", "Yuki Midorikawa", "Supernatural", "Yokai stories."),
        ] {
            db.upsert_manga(&MangaItem {
                source_id: sid,
                url: url.into(),
                title: title.into(),
                author: author.into(),
                genre: genre.into(),
                description: desc.into(),
                in_library: true,
                ..Default::default()
            })
            .unwrap();
        }
        let mut st = crate::ui::AppState::new(1.0);
        st.load_from_db(&db);
        st.sources = vec![
            crate::model::SourceInfo { id: 10, name: "MangaDex".into(), lang: "en".into(), ..Default::default() },
            crate::model::SourceInfo { id: 20, name: "Bato".into(), lang: "en".into(), ..Default::default() },
        ];
        let titles = |st: &crate::ui::AppState| st.visible_library().into_iter().map(|m| m.title).collect::<Vec<_>>();

        // Title match beats description match even though "Alpha Tale" sorts alphabetically earlier.
        st.library_query = "witch".into();
        assert_eq!(titles(&st), vec!["Strongest Witch", "Alpha Tale"]);

        // Source + exclusion query.
        st.library_query = "source:mangadex -comedy".into();
        assert_eq!(titles(&st), vec!["Alpha Tale"]);

        // Typo + apostrophe query.
        st.library_query = "natsme yokai".into();
        assert_eq!(titles(&st), vec!["Natsume's Book of Friends"]);
    }
}
