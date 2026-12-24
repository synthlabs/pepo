use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::RngExt;

use crate::message::{MentionFragment, MessagePart};

use super::roster::MentionTarget;
use super::MessageConfig;

const OPENERS: &[&str] = &[
    "yo",
    "wait",
    "honestly",
    "ok but",
    "nah",
    "lowkey",
    "chat",
    "hold on",
    "ngl",
    "real talk",
    "bro",
    "actually",
    "no joke",
    "listen",
    "idk",
    "tbh",
    "hold up",
    "ayoo",
];

const SUBJECTS: &[&str] = &[
    "that play",
    "this boss",
    "the music",
    "that timing",
    "this map",
    "that clutch",
    "this build",
    "that jump",
    "the audio",
    "this game",
    "that rng",
    "this level",
    "that parry",
    "the pacing",
    "this run",
    "that dodge",
    "the lighting",
    "that combo",
    "this fight",
    "that save",
    "the soundtrack",
    "that movement",
];

const POS_REACTIONS: &[&str] = &[
    "clean",
    "insane",
    "so good",
    "actual cinema",
    "goated",
    "huge",
    "locked in",
    "peak",
    "smooth",
    "actually fire",
    "crisp",
    "unreal",
    "so clean",
    "pure gold",
    "next level",
    "effortless",
    "ridiculous",
    "legendary",
];

const NEG_REACTIONS: &[&str] = &[
    "cursed",
    "brutal",
    "unlucky",
    "so close",
    "scuffed",
    "chaotic",
    "actually tragic",
    "rough",
    "painful",
    "cooked",
    "wild",
    "doomed",
    "unhinged",
    "impossible",
];

const VERB_PHRASES: &[&str] = &[
    "came out of nowhere",
    "saved the run",
    "caught me off guard",
    "hit different",
    "went crazy",
    "actually worked",
    "barely survived",
    "broke the physics",
    "deserves a clip",
    "melted the health bar",
    "changed everything",
    "was not on my bingo card",
    "made zero sense",
    "looked so clean",
    "almost ended it",
    "just carried",
    "felt effortless",
    "turned the whole match around",
    "went way harder than expected",
    "stole the whole show",
];

const SHORT_BURSTS: &[&str] = &[
    "no way",
    "lets go",
    "sheesh",
    "gg",
    "nice",
    "wait what",
    "true",
    "real",
    "classic",
    "called it",
    "ez",
    "rip",
    "huge",
    "lmao",
    "w",
    "clutch",
    "not like this",
    "first try",
    "cinema",
    "clean",
    "huge w",
    "that was close",
];

const QUESTIONS: &[&str] = &[
    "did anyone clip that",
    "what song is this",
    "is this hard mode",
    "how did that even hit",
    "are we resetting or sending it",
    "what build is this",
    "how many attempts so far",
    "wait did that count",
    "is this the last stage",
    "did the patch change that",
    "how much hp was left",
    "wait where did the boss go",
    "are we doing another run after this",
    "what controller layout is that",
    "does that skip still work",
    "who else saw that frame",
];

const CLOSERS: &[&str] = &[
    "tho",
    "fr",
    "tbh",
    "rn",
    "somehow",
    "every single time",
    "again",
    "already",
    "for real",
    "no cap",
    "honestly",
    "every time",
    "at this point",
    "on stream too",
];

const MENTION_LEADS: &[&str] = &[
    "true",
    "good point",
    "yeah",
    "facts",
    "same",
    "agreed",
    "wait",
    "nah",
    "lol",
    "welcome back",
    "for real",
    "exactly",
    "fair enough",
    "100 percent",
];

const CLAUSE_JOINERS: &[&str] = &[", ", " — ", " and ", " because "];

#[derive(Clone, Copy)]
enum Archetype {
    EmoteOnly,
    ShortReaction,
    Commentary,
    Question,
    HypeCombo,
    MentionReply,
    MultiClause,
}

enum Segment {
    Prose(String),
    Emote(String),
    Mention(MentionTarget),
}

fn pick_archetype(config: &MessageConfig, has_emotes: bool, rng: &mut StdRng) -> Archetype {
    let w = &config.archetypes;
    let emote_weight = if has_emotes { w.emote_only } else { 0 };
    let candidates = [
        (Archetype::EmoteOnly, emote_weight),
        (Archetype::ShortReaction, w.short_reaction),
        (Archetype::Commentary, w.commentary),
        (Archetype::Question, w.question),
        (Archetype::HypeCombo, w.hype_combo),
        (Archetype::MentionReply, w.mention_reply),
        (Archetype::MultiClause, w.multi_clause),
    ];
    let total: u32 = candidates.iter().map(|(_, weight)| *weight).sum();
    if total == 0 {
        return Archetype::ShortReaction;
    }
    let mut roll = rng.random_range(0..total);
    for (kind, weight) in candidates {
        if roll < weight {
            return kind;
        }
        roll -= weight;
    }
    Archetype::ShortReaction
}

fn pick_str(pool: &[&'static str], rng: &mut StdRng) -> &'static str {
    pool.choose(rng).expect("non-empty stub pool")
}

fn pick_emote(emotes: &[String], rng: &mut StdRng) -> Option<String> {
    emotes.choose(rng).cloned()
}

fn should_include_emote(emotes: &[String], chance: f64, rng: &mut StdRng) -> bool {
    let chance = chance.clamp(0.0, 1.0);
    !emotes.is_empty() && chance > 0.0 && rng.random_bool(chance)
}

fn build_commentary_clause(rng: &mut StdRng) -> String {
    let subject = pick_str(SUBJECTS, rng);
    let body = if rng.random_bool(0.52) {
        format!("{subject} {}", pick_str(VERB_PHRASES, rng))
    } else {
        let reaction = if rng.random_bool(0.62) {
            pick_str(POS_REACTIONS, rng)
        } else {
            pick_str(NEG_REACTIONS, rng)
        };
        format!("{subject} is {reaction}")
    };
    if rng.random_bool(0.32) {
        format!("{body} {}", pick_str(CLOSERS, rng))
    } else {
        body
    }
}

fn elongate_one_word(prose: &str, rng: &mut StdRng) -> String {
    let words: Vec<&str> = prose.split(' ').collect();
    let eligible: Vec<usize> = words
        .iter()
        .enumerate()
        .filter_map(|(i, w)| {
            let valid = w.len() >= 2 && w.bytes().all(|b| b.is_ascii_alphabetic());
            valid.then_some(i)
        })
        .collect();
    if eligible.is_empty() {
        return prose.to_owned();
    }
    let idx = eligible[rng.random_range(0..eligible.len())];
    let target = words[idx];
    let repeat = rng.random_range(2..=3);
    let mut chars: Vec<char> = target.chars().collect();
    let stretch_pos = chars
        .iter()
        .rposition(|c| matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u'))
        .unwrap_or(chars.len() - 1);
    let ch = chars[stretch_pos];
    for _ in 0..repeat {
        chars.insert(stretch_pos, ch);
    }
    let stretched: String = chars.into_iter().collect();
    let mut out = Vec::with_capacity(words.len());
    for (i, word) in words.into_iter().enumerate() {
        if i == idx {
            out.push(stretched.as_str());
        } else {
            out.push(word);
        }
    }
    out.join(" ")
}

fn apply_prose_transforms(
    mut prose: String,
    caps_chance: f64,
    elongation_chance: f64,
    punctuation_chance: f64,
    question_punct: bool,
    hype_punct: bool,
    rng: &mut StdRng,
) -> String {
    let elong = elongation_chance.clamp(0.0, 1.0);
    if elong > 0.0 && rng.random_bool(elong) {
        prose = elongate_one_word(&prose, rng);
    }

    let caps = caps_chance.clamp(0.0, 1.0);
    if caps > 0.0 && rng.random_bool(caps) {
        prose = prose.to_ascii_uppercase();
    } else if rng.random_bool(0.18) {
        let mut chars = prose.chars();
        if let Some(first) = chars.next() {
            let mut capitalized = String::with_capacity(prose.len());
            capitalized.push(first.to_ascii_uppercase());
            capitalized.push_str(chars.as_str());
            prose = capitalized;
        }
    }

    let punct = punctuation_chance.clamp(0.0, 1.0);
    if question_punct {
        if rng.random_bool(0.75) {
            prose.push('?');
        } else if punct > 0.0 && rng.random_bool(punct) {
            prose.push_str("?!");
        }
    } else if hype_punct {
        if punct > 0.0 && rng.random_bool((punct * 1.8).min(0.85)) {
            prose.push_str(if rng.random_bool(0.55) { "!" } else { "!!" });
        }
    } else if punct > 0.0 && rng.random_bool(punct) {
        let mark = match rng.random_range(0..4) {
            0 => "!",
            1 => "!!",
            2 => "...",
            _ => "?",
        };
        prose.push_str(mark);
    }

    prose
}

fn assemble_segments(segments: Vec<Segment>) -> (String, Vec<MessagePart>) {
    let mut text = String::new();
    let mut parts: Vec<MessagePart> = Vec::new();

    let push_text = |text: &mut String, parts: &mut Vec<MessagePart>, slice: &str| {
        if slice.is_empty() {
            return;
        }
        text.push_str(slice);
        if let Some(MessagePart::Text(last)) = parts.last_mut() {
            last.push_str(slice);
        } else {
            parts.push(MessagePart::Text(slice.to_owned()));
        }
    };

    for segment in segments {
        let is_empty = match &segment {
            Segment::Prose(s) | Segment::Emote(s) => s.trim().is_empty(),
            Segment::Mention(m) => m.login.trim().is_empty(),
        };
        if is_empty {
            continue;
        }
        if !text.is_empty() {
            push_text(&mut text, &mut parts, " ");
        }
        match segment {
            Segment::Prose(s) => {
                let normalized = s.split_whitespace().collect::<Vec<_>>().join(" ");
                push_text(&mut text, &mut parts, &normalized);
            }
            Segment::Emote(e) => {
                push_text(&mut text, &mut parts, e.trim());
            }
            Segment::Mention(target) => {
                let mention_text = format!("@{}", target.login);
                text.push_str(&mention_text);
                parts.push(MessagePart::Mention(MentionFragment {
                    index: 0,
                    text: mention_text,
                    login: target.login,
                    user_id: target.user_id,
                    display_name: target.display_name,
                }));
            }
        }
    }

    if text.is_empty() {
        text.push_str("gg");
        parts.push(MessagePart::Text("gg".to_owned()));
    }
    (text, parts)
}

pub(crate) fn generate_message(
    config: &MessageConfig,
    emotes: &[String],
    mention_target: Option<&MentionTarget>,
    rng: &mut StdRng,
) -> (String, Vec<MessagePart>) {
    let has_emotes = !emotes.is_empty();
    let mut archetype = pick_archetype(config, has_emotes, rng);
    if matches!(archetype, Archetype::MentionReply) && mention_target.is_none() {
        archetype = Archetype::ShortReaction;
    }

    let mut segments = Vec::new();
    match archetype {
        Archetype::EmoteOnly => {
            let count = match rng.random_range(0..100) {
                0..=39 => 1,
                40..=74 => 2,
                75..=91 => 3,
                _ => 4,
            };
            if rng.random_bool(0.55) {
                if let Some(emote) = pick_emote(emotes, rng) {
                    for _ in 0..count {
                        segments.push(Segment::Emote(emote.clone()));
                    }
                }
            } else {
                for _ in 0..count {
                    if let Some(emote) = pick_emote(emotes, rng) {
                        segments.push(Segment::Emote(emote));
                    }
                }
            }
        }
        Archetype::ShortReaction => {
            let core = if rng.random_bool(0.65) {
                pick_str(SHORT_BURSTS, rng)
            } else if rng.random_bool(0.6) {
                pick_str(POS_REACTIONS, rng)
            } else {
                pick_str(NEG_REACTIONS, rng)
            };
            let raw = if rng.random_bool(0.35) {
                format!("{} {core}", pick_str(OPENERS, rng))
            } else {
                core.to_owned()
            };
            let prose = apply_prose_transforms(
                raw,
                config.caps_chance,
                config.elongation_chance,
                config.punctuation_chance,
                false,
                false,
                rng,
            );
            let with_emote = should_include_emote(emotes, config.emote_chance, rng);
            if with_emote && rng.random_bool(0.20) {
                if let Some(emote) = pick_emote(emotes, rng) {
                    segments.push(Segment::Emote(emote));
                }
                segments.push(Segment::Prose(prose));
            } else {
                segments.push(Segment::Prose(prose));
                if with_emote {
                    if let Some(emote) = pick_emote(emotes, rng) {
                        segments.push(Segment::Emote(emote));
                    }
                }
            }
        }
        Archetype::Commentary => {
            let clause = build_commentary_clause(rng);
            let raw = if rng.random_bool(0.4) {
                format!("{} {clause}", pick_str(OPENERS, rng))
            } else {
                clause
            };
            let prose = apply_prose_transforms(
                raw,
                config.caps_chance * 0.5,
                config.elongation_chance * 0.7,
                config.punctuation_chance,
                false,
                false,
                rng,
            );
            segments.push(Segment::Prose(prose));
            if should_include_emote(emotes, config.emote_chance, rng) {
                if let Some(emote) = pick_emote(emotes, rng) {
                    segments.push(Segment::Emote(emote));
                }
            }
        }
        Archetype::Question => {
            let q = pick_str(QUESTIONS, rng);
            let raw = if rng.random_bool(0.32) {
                format!("{} {q}", pick_str(OPENERS, rng))
            } else {
                q.to_owned()
            };
            let prose = apply_prose_transforms(
                raw,
                config.caps_chance * 0.35,
                config.elongation_chance * 0.5,
                config.punctuation_chance,
                true,
                false,
                rng,
            );
            segments.push(Segment::Prose(prose));
            if should_include_emote(emotes, config.emote_chance * 0.65, rng) {
                if let Some(emote) = pick_emote(emotes, rng) {
                    segments.push(Segment::Emote(emote));
                }
            }
        }
        Archetype::HypeCombo => {
            let burst = if rng.random_bool(0.6) {
                pick_str(SHORT_BURSTS, rng)
            } else {
                pick_str(POS_REACTIONS, rng)
            };
            let raw = if rng.random_bool(0.45) {
                format!("{burst} {}", pick_str(POS_REACTIONS, rng))
            } else {
                burst.to_owned()
            };
            let prose = apply_prose_transforms(
                raw,
                (config.caps_chance * 3.0).clamp(0.0, 1.0),
                (config.elongation_chance * 2.5).clamp(0.0, 1.0),
                config.punctuation_chance,
                false,
                true,
                rng,
            );
            segments.push(Segment::Prose(prose));
            if should_include_emote(emotes, (config.emote_chance * 1.4).min(0.95), rng) {
                let count = if rng.random_bool(0.45) { 2 } else { 1 };
                for _ in 0..count {
                    if let Some(emote) = pick_emote(emotes, rng) {
                        segments.push(Segment::Emote(emote));
                    }
                }
            }
        }
        Archetype::MentionReply => {
            let target = mention_target
                .expect("checked mention_target above")
                .clone();
            let lead = pick_str(MENTION_LEADS, rng);
            let raw = if rng.random_bool(0.5) {
                format!("{lead} {}", build_commentary_clause(rng))
            } else {
                format!("{lead} {}", pick_str(SHORT_BURSTS, rng))
            };
            let prose = apply_prose_transforms(
                raw,
                config.caps_chance * 0.4,
                config.elongation_chance * 0.6,
                config.punctuation_chance,
                false,
                false,
                rng,
            );
            let at_start = rng.random_bool(0.75);
            if at_start {
                segments.push(Segment::Mention(target));
                segments.push(Segment::Prose(prose));
            } else {
                segments.push(Segment::Prose(prose));
                segments.push(Segment::Mention(target));
            }
            if should_include_emote(emotes, config.emote_chance * 0.8, rng) {
                if let Some(emote) = pick_emote(emotes, rng) {
                    segments.push(Segment::Emote(emote));
                }
            }
        }
        Archetype::MultiClause => {
            let first = build_commentary_clause(rng);
            let second = if rng.random_bool(0.55) {
                build_commentary_clause(rng)
            } else {
                format!("{} {}", pick_str(OPENERS, rng), pick_str(SHORT_BURSTS, rng))
            };
            let joiner = pick_str(CLAUSE_JOINERS, rng);
            let with_mid_emote =
                should_include_emote(emotes, config.emote_chance * 0.45, rng) && joiner != ", ";
            if with_mid_emote {
                let p1 = apply_prose_transforms(
                    first,
                    config.caps_chance * 0.3,
                    config.elongation_chance * 0.5,
                    0.0,
                    false,
                    false,
                    rng,
                );
                let p2 = apply_prose_transforms(
                    second,
                    config.caps_chance * 0.3,
                    config.elongation_chance * 0.5,
                    config.punctuation_chance,
                    false,
                    false,
                    rng,
                );
                segments.push(Segment::Prose(p1));
                if let Some(emote) = pick_emote(emotes, rng) {
                    segments.push(Segment::Emote(emote));
                }
                segments.push(Segment::Prose(p2));
            } else {
                let combined = format!("{first}{joiner}{second}");
                let prose = apply_prose_transforms(
                    combined,
                    config.caps_chance * 0.3,
                    config.elongation_chance * 0.5,
                    config.punctuation_chance,
                    false,
                    false,
                    rng,
                );
                segments.push(Segment::Prose(prose));
                if should_include_emote(emotes, config.emote_chance, rng) {
                    if let Some(emote) = pick_emote(emotes, rng) {
                        segments.push(Segment::Emote(emote));
                    }
                }
            }
        }
    }

    // Optional opportunistic mention on non-MentionReply messages when configured.
    let mention_chance = config.mention_chance.clamp(0.0, 1.0);
    if !matches!(archetype, Archetype::MentionReply | Archetype::EmoteOnly)
        && mention_chance > 0.0
        && rng.random_bool(mention_chance)
    {
        if let Some(target) = mention_target {
            segments.insert(0, Segment::Mention(target.clone()));
        }
    }

    assemble_segments(segments)
}
