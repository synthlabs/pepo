use std::collections::HashSet;

use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::RngExt;

use super::{BadgeSpec, ChatterConfig, ChatterIdentity};

pub(crate) const FALLBACK_EMOTES: &[&str] = &[
    "Kappa",
    "LUL",
    "PogChamp",
    "KEKW",
    "PepeLaugh",
    "monkaS",
    "Sadge",
    "catJAM",
    "Clap",
    "OMEGALUL",
    "PauseChamp",
    "NODDERS",
    "peepoHappy",
    "FeelsGoodMan",
    "EZ",
    "WutFace",
];

const NAME_STUBS: &[&str] = &[
    "acorn", "amber", "arc", "aspen", "astro", "atlas", "badger", "basil", "berry", "boba",
    "breeze", "briar", "brook", "cedar", "cinder", "clover", "cobalt", "comet", "coral", "cosmic",
    "cricket", "cypress", "dawn", "delta", "drift", "dusk", "echo", "ember", "fable", "falcon",
    "fern", "finch", "fjord", "flint", "frost", "glade", "glint", "harbor", "hazel", "indigo",
    "iris", "jasper", "juniper", "kelp", "kestrel", "kiwi", "lantern", "linden", "lotus", "lunar",
    "lynx", "maple", "meadow", "mint", "mochi", "moss", "nebula", "nimbus", "nova", "oak", "orbit",
    "otter", "pebble", "pepper", "pine", "pixel", "plum", "prism", "quartz", "raven", "reed",
    "ripple", "river", "robin", "sage", "saffron", "slate", "solar", "spark", "sprout", "starling",
    "summit", "thistle", "timber", "topaz", "vapor", "velvet", "waffle", "willow", "wren",
    "zephyr",
];

const NON_ASCII_TOKENS: &[&str] = &[
    "もち",
    "そら",
    "ほし",
    "ねこ",
    "かぜ",
    "ゆき",
    "하늘",
    "별빛",
    "구름",
    "여우",
    "달빛",
    "바람",
    "искра",
    "ветер",
    "лиса",
    "облако",
    "луна",
    "сосна",
];

const TWITCH_COLORS: &[&str] = &[
    "#FF0000", "#0000FF", "#008000", "#B22222", "#FF7F50", "#9ACD32", "#FF4500", "#2E8B57",
    "#DAA520", "#D2691E", "#5F9EA0", "#1E90FF", "#FF69B4", "#8A2BE2", "#00FF7F",
];

pub(crate) fn default_badges() -> Vec<BadgeSpec> {
    vec![
        BadgeSpec::new("subscriber", "0"),
        BadgeSpec::new("vip", "1"),
        BadgeSpec::new("moderator", "1"),
        BadgeSpec::new("founder", "0"),
        BadgeSpec::new("turbo", "1"),
        BadgeSpec::new("premium", "1"),
    ]
}

#[derive(Clone, Copy)]
enum UsernamePattern {
    Single,
    Underscore,
    Numeric,
    UnderscoreNumeric,
    CamelCase,
}

fn pick_pattern(rng: &mut StdRng) -> UsernamePattern {
    match rng.random_range(0..100) {
        0..=14 => UsernamePattern::Single,
        15..=44 => UsernamePattern::Underscore,
        45..=64 => UsernamePattern::Numeric,
        65..=82 => UsernamePattern::UnderscoreNumeric,
        _ => UsernamePattern::CamelCase,
    }
}

fn capitalize_ascii(stub: &str) -> String {
    let mut chars = stub.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(stub.len());
    out.push(first.to_ascii_uppercase());
    out.push_str(chars.as_str());
    out
}

fn pick_distinct_stubs(rng: &mut StdRng) -> (&'static str, &'static str) {
    let first = *NAME_STUBS.choose(rng).expect("non-empty NAME_STUBS");
    let mut second = *NAME_STUBS.choose(rng).expect("non-empty NAME_STUBS");
    if second == first {
        let idx = NAME_STUBS.iter().position(|&s| s == first).unwrap_or(0);
        second = NAME_STUBS[(idx + 1) % NAME_STUBS.len()];
    }
    (first, second)
}

fn clamp_login_pair(login: String, display_name: String) -> (String, String) {
    let mut clean_login: String = login
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
        .collect();
    while clean_login.starts_with('_') {
        clean_login.remove(0);
    }
    if clean_login.len() > 25 {
        clean_login.truncate(25);
    }
    while clean_login.len() < 3 {
        clean_login.push('x');
    }

    let clean_display = if display_name.eq_ignore_ascii_case(&clean_login) {
        display_name
    } else if display_name.is_ascii() {
        clean_login.clone()
    } else {
        display_name
    };
    (clean_login, clean_display)
}

fn generate_login_and_display(
    rng: &mut StdRng,
    active_logins: &HashSet<String>,
    non_ascii_chance: f64,
) -> (String, String) {
    for attempt in 0..32 {
        let pattern = pick_pattern(rng);
        let (raw_login, raw_display) = match pattern {
            UsernamePattern::Single => {
                let stub = *NAME_STUBS.choose(rng).expect("non-empty NAME_STUBS");
                let display = if rng.random_bool(0.5) {
                    capitalize_ascii(stub)
                } else {
                    stub.to_owned()
                };
                (stub.to_owned(), display)
            }
            UsernamePattern::Underscore => {
                let (a, b) = pick_distinct_stubs(rng);
                let login = format!("{a}_{b}");
                let display = if rng.random_bool(0.35) {
                    format!("{}_{}", capitalize_ascii(a), capitalize_ascii(b))
                } else {
                    login.clone()
                };
                (login, display)
            }
            UsernamePattern::Numeric => {
                let stub = *NAME_STUBS.choose(rng).expect("non-empty NAME_STUBS");
                let digits = match rng.random_range(0..3) {
                    0 => rng.random_range(10..100),
                    1 => rng.random_range(100..1000),
                    _ => rng.random_range(1000..10000),
                };
                let login = format!("{stub}{digits}");
                let display = if rng.random_bool(0.4) {
                    format!("{}{digits}", capitalize_ascii(stub))
                } else {
                    login.clone()
                };
                (login, display)
            }
            UsernamePattern::UnderscoreNumeric => {
                let (a, b) = pick_distinct_stubs(rng);
                let digits = if rng.random_bool(0.6) {
                    rng.random_range(10..100)
                } else {
                    rng.random_range(100..1000)
                };
                let login = format!("{a}_{b}{digits}");
                let display = if rng.random_bool(0.3) {
                    format!("{}_{}{digits}", capitalize_ascii(a), capitalize_ascii(b))
                } else {
                    login.clone()
                };
                (login, display)
            }
            UsernamePattern::CamelCase => {
                let (a, b) = pick_distinct_stubs(rng);
                let display = format!("{}{}", capitalize_ascii(a), capitalize_ascii(b));
                let login = display.to_ascii_lowercase();
                (login, display)
            }
        };

        let (login, mut display_name) = clamp_login_pair(raw_login, raw_display);
        if active_logins.contains(&login) {
            if attempt < 24 {
                continue;
            }
            let suffix = rng.random_range(10..9999);
            let base_len = login.len().min(21);
            let candidate = format!("{}{suffix}", &login[..base_len]);
            if active_logins.contains(&candidate) {
                continue;
            }
            display_name = candidate.clone();
            return maybe_apply_non_ascii(candidate, display_name, non_ascii_chance, rng);
        }
        return maybe_apply_non_ascii(login, display_name, non_ascii_chance, rng);
    }

    // Guaranteed unique fallback.
    let mut counter = active_logins.len() + 1;
    loop {
        let login = format!("viewer_{counter}");
        if !active_logins.contains(&login) {
            return maybe_apply_non_ascii(login.clone(), login, non_ascii_chance, rng);
        }
        counter += 1;
    }
}

fn maybe_apply_non_ascii(
    login: String,
    default_display: String,
    non_ascii_chance: f64,
    rng: &mut StdRng,
) -> (String, String) {
    let chance = non_ascii_chance.clamp(0.0, 1.0);
    if chance > 0.0 && rng.random_bool(chance) {
        let first = *NON_ASCII_TOKENS
            .choose(rng)
            .expect("non-empty NON_ASCII_TOKENS");
        let display = if rng.random_bool(0.45) {
            let second = *NON_ASCII_TOKENS
                .choose(rng)
                .expect("non-empty NON_ASCII_TOKENS");
            if second == first {
                first.to_owned()
            } else {
                format!("{first}{second}")
            }
        } else {
            first.to_owned()
        };
        (login, display)
    } else {
        (login, default_display)
    }
}

fn pick_color(empty_chance: f64, rng: &mut StdRng) -> String {
    let chance = empty_chance.clamp(0.0, 1.0);
    if chance > 0.0 && rng.random_bool(chance) {
        return String::new();
    }
    (*TWITCH_COLORS.choose(rng).expect("non-empty TWITCH_COLORS")).to_owned()
}

pub(crate) fn pick_badges(
    badge_pool: &[BadgeSpec],
    config: &ChatterConfig,
    rng: &mut StdRng,
) -> Vec<BadgeSpec> {
    let badge_chance = config.badge_chance.clamp(0.0, 1.0);
    if badge_pool.is_empty()
        || config.max_badges == 0
        || badge_chance == 0.0
        || !rng.random_bool(badge_chance)
    {
        return Vec::new();
    }

    let desired = rng.random_range(1..=config.max_badges);
    let mut chosen = Vec::with_capacity(desired);
    let mut seen_sets = HashSet::with_capacity(desired);

    for _ in 0..(desired * 4) {
        if chosen.len() >= desired {
            break;
        }
        let spec = badge_pool.choose(rng).expect("non-empty badge_pool");
        if seen_sets.insert(spec.set_id.as_str()) {
            chosen.push(spec.clone());
        }
    }
    chosen
}

pub(crate) fn generate_identity(
    user_id: String,
    reserved_logins: &HashSet<String>,
    config: &ChatterConfig,
    rng: &mut StdRng,
) -> ChatterIdentity {
    let (login, display_name) =
        generate_login_and_display(rng, reserved_logins, config.non_ascii_display_name_chance);
    let color = pick_color(config.empty_color_chance, rng);
    ChatterIdentity {
        user_id,
        login,
        display_name,
        color,
    }
}
