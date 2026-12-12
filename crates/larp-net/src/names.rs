//! Names nobody should have to read: slurs, sexual and hateful words. A
//! player's game will not save one (`sixm`'s name prompt) and a server will
//! not let one in, as either would any other name it refuses.
//!
//! Names are short (3–16 letters, digits, spaces, `_` and `-`). A name is
//! read as its words (split at separators, and where a capital starts one),
//! digits read as the letters they stand for (`5h1t`) and letters typed
//! more than once read once (`fuuuck`). A word is looked for inside each of
//! the name's words, never across the gap between two (`Push It`, `Magic
//! Untold`), except where the pieces are single letters (`f_u_c_k`). Words
//! made of two (`blow job`) are looked for across one gap as well. Words
//! that are often part of harmless ones (`cock` in *peacock*) count only
//! standing alone, and words that are also names (`Dick`) only with another
//! that makes them crude. Nothing like this catches everything; it keeps
//! the obvious out.

/// Why a server refuses such a name. It starts as other refusals of a
/// name do, so a player's game asks for another.
pub const REFUSED: &str = "Character name required: that name is not allowed. Choose another.";

/// Found anywhere inside one of the name's words.
const ANYWHERE: &[&str] = &[
    "fuck", "fvck", "phuck", "shit", "cunt", "nigger", "nigga", "nlgger", "faggot", "bitch",
    "biatch", "whore", "slut", "wank", "twat", "pussy", "penis", "vagina", "porn", "dildo",
    "hitler", "retard", "jizz", "rapist", "pedo", "paedo", "molest", "incest", "gestapo", "tranny",
    "shemale", "bollock", "bastard",
];

/// Made of two words: found inside one of the name's words, or starting
/// across the gap between two (`Blow Job`, `Big Dick`).
const JOINED: &[&str] = &[
    "motherf",
    "asshole",
    "ashole",
    "arsehole",
    "cocksuck",
    "blowjob",
    "handjob",
    "cumshot",
    "siegheil",
    "dickhead",
    "bigdick",
    "hugedick",
    "suckdick",
    "suckmydick",
    "mydick",
];

/// Found only as a word of their own.
const ALONE: &[&str] = &[
    "fuk", "fuq", "fck", "ass", "arse", "rape", "raped", "raper", "cock", "anal", "anus", "cum",
    "tit", "tits", "boob", "boobs", "sex", "nazi", "fag", "homo", "spic", "chink", "kike", "gook",
    "coon", "wop", "nig", "niga", "hoe", "thot", "nude", "nudes", "milf", "kkk",
];

/// Harmless words an [`ANYWHERE`] word is part of.
const HARMLESS: &[&str] = &[
    "scunthorpe",
    "snigger",
    "niggle",
    "shitake",
    "shiitake",
    "yoshit",
    "toshit",
    "hoshit",
    "sushit",
    "nigeria",
    "therapist",
    "penistone",
    "swank",
    "pedometer",
    "torpedo",
    "speedo",
    "pedal",
    "pedant",
    "pedestal",
    "pedestrian",
    "pediatric",
    "encyclopedia",
    "expedo",
];

/// A word read with each run of one letter as one letter is still the word
/// looked for: always where it has no doubled letters, and where it is
/// long enough not to be another word.
fn singly(bad: &str) -> Option<String> {
    let single = once(bad);
    (single == bad || single.len() >= 5).then_some(single)
}

/// What a character stands for, when written for one: digits and symbols
/// for letters.
fn letter(c: char) -> Option<char> {
    Some(match c.to_ascii_lowercase() {
        '0' => 'o',
        '1' | '!' | '|' => 'i',
        '3' => 'e',
        '4' | '@' => 'a',
        '5' | '$' => 's',
        '7' | '+' => 't',
        '8' => 'b',
        '9' => 'g',
        c if c.is_ascii_alphabetic() => c,
        _ => return None,
    })
}

/// The letters of a word.
fn letters(word: &str) -> String {
    word.chars().filter_map(letter).collect()
}

/// Each run of one letter read once.
fn once(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// The name's words: split at anything not a letter or digit, and where a
/// capital follows a small letter (`BigDick` is `big`, `dick`). Single
/// letters next to each other are one word (`f_u_c_k` is `fuck`).
fn words(name: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut word = String::new();
    let mut last_small = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() {
            pieces.push(std::mem::take(&mut word));
            last_small = false;
            continue;
        }
        if c.is_ascii_uppercase() && last_small {
            pieces.push(std::mem::take(&mut word));
        }
        last_small = c.is_ascii_lowercase();
        word.push(c);
    }
    pieces.push(word);
    let mut words: Vec<String> = Vec::new();
    let mut letters_run = false;
    for piece in pieces.iter().map(|w| letters(w)).filter(|w| !w.is_empty()) {
        let single = piece.len() == 1;
        match words.last_mut() {
            Some(last) if single && letters_run => last.push_str(&piece),
            _ => words.push(piece),
        }
        letters_run = single;
    }
    words
}

/// Whether `name` holds a word no name should, as written or with the
/// starts of two of its words swapped (`Nay Gigger`).
pub fn offensive(name: &str) -> bool {
    let words = words(name);
    if words.iter().any(|w| inside(w) || alone(w)) {
        return true;
    }
    words.windows(2).any(|pair| {
        across(&pair[0], &pair[1])
            || swaps(&pair[0], &pair[1])
                .into_iter()
                .any(|(a, b)| whole(&a) || whole(&b))
    })
}

/// Two words with their first letters swapped, and with the consonants
/// before their first vowels swapped (`Shy Fit`, `Fy Shit`).
fn swaps(a: &str, b: &str) -> Vec<(String, String)> {
    let split = |w: &str, at: usize| (w[..at].to_owned(), w[at..].to_owned());
    let onset = |w: &str| w.find(|c| "aeiouy".contains(c)).unwrap_or(w.len()).max(1);
    let mut out = Vec::new();
    for (i, j) in [(1, 1), (onset(a), onset(b))] {
        if i <= a.len() && j <= b.len() {
            let ((a1, a2), (b1, b2)) = (split(a, i), split(b, j));
            if a1 != b1 {
                out.push((b1.clone() + &a2, a1 + &b2));
            }
        }
    }
    out
}

/// `word` as written and read once, harmless words in it taken out.
fn readings(word: &str) -> [String; 2] {
    let clear = |s: &str| {
        let mut s = s.to_owned();
        for harmless in HARMLESS {
            s = s.replace(harmless, " ");
            s = s.replace(&once(harmless), " ");
        }
        s
    };
    [clear(word), clear(&once(word))]
}

/// Whether a word of [`ANYWHERE`] or [`JOINED`] is inside `word`.
fn inside(word: &str) -> bool {
    let [all, single] = readings(word);
    ANYWHERE
        .iter()
        .chain(JOINED)
        .any(|bad| all.contains(bad) || singly(bad).is_some_and(|b| single.contains(&b)))
}

/// Whether `word` is one of [`ALONE`].
fn alone(word: &str) -> bool {
    let single = once(word);
    ALONE.iter().any(|bad| {
        word == *bad || word.strip_suffix('s') == Some(bad) || (once(bad) == *bad && single == *bad)
    })
}

/// Whether `word` is, whole, a word of [`ANYWHERE`] (or more than one).
fn whole(word: &str) -> bool {
    let single = once(word);
    ANYWHERE.iter().any(|bad| {
        word == *bad
            || word.strip_suffix('s') == Some(bad)
            || singly(bad).is_some_and(|b| single == b)
    })
}

/// Whether a word of [`JOINED`] starts in `a` and runs on into `b`.
fn across(a: &str, b: &str) -> bool {
    [(a.to_owned(), b.to_owned()), (once(a), once(b))]
        .iter()
        .any(|(a, b)| {
            let joined = format!("{a}{b}");
            JOINED.iter().any(|bad| {
                bad.len() > a.len() && bad.starts_with(a.as_str()) && joined.starts_with(bad)
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_disguised_words_are_caught() {
        for name in [
            "fuck",
            "FuckYou",
            "f_u_c_k",
            "fuuuuck",
            "Sh1tHead",
            "5hit",
            "n1gg3r",
            "Big Dick",
            "BigDick",
            "big_dick",
            "Dickhead",
            "Blow Job",
            "Sieg Heil",
            "Mother Fucker",
            "F U C K",
            "xX-rape-Xx",
            "Hitler99",
            "a55hole",
            "CUNT",
            "ass",
            "Nazis",
            "fuk",
            "Niiigger",
            "KKK",
            "Nay Gigger",
            "nay_gigger",
            "NayGigger",
            "N4y G1gg3r",
            "Hat Bitch",
            "Cool Runt",
        ] {
            assert!(offensive(name), "{name} let through");
        }
    }

    #[test]
    fn ordinary_names_are_left_alone() {
        for name in [
            "Sam",
            "Scunthorpe",
            "Peacock",
            "Hancock",
            "Dickens",
            "grape juice",
            "Assassin",
            "Classic",
            "Bass Player",
            "Therapist",
            "Cumberland",
            "Analyst",
            "Titan",
            "Sussex",
            "Nigel",
            "Shiitake",
            "Torpedo",
            "Cocktail",
            "Japan",
            "Mike_92",
            "Night Rider",
            "Essex",
            "Bob",
            "Bobs",
            "As Is",
            "Fukuda",
            "Yoshitaka",
            "Swanky",
            "Penistone",
            "Pedro",
            "Nigeria",
            "Nick Gigs",
            "Gay Pride",
            "Sun Cut",
            "Big Ben",
            "Hot Rod",
            "Fast Car",
            "Push It",
            "Finish It",
            "Sushi Time",
            "Matsushita",
            "Josh Itoh",
            "Magic Untold",
            "Snow White",
            "Dick Tracy",
            "Dick",
            "Moby Dick",
            "Phil Dickson",
        ] {
            assert!(!offensive(name), "{name} refused");
        }
    }
}
