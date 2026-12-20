use std::ops::Range;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tracing::trace;

use crate::emote::{cache::EmoteCacheTrait, Emote};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, specta::Type)]
pub enum Fragment {
    Text(TextFragment),
    Emote(EmoteFragment),
    Cheer(CheerFragment),
    Mention(MentionFragment),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, specta::Type)]
pub struct MentionFragment {
    pub index: u64,
    pub text: String,
    pub login: String,
    pub user_id: Option<String>,
    pub display_name: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, specta::Type)]
pub struct TextFragment {
    pub index: u64,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, specta::Type)]
pub struct EmoteFragment {
    pub index: u64,
    pub emote: Arc<Emote>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, specta::Type)]
pub struct CheerFragment {
    pub index: u64,
    pub text: String,
}

#[derive(Debug)]
pub(crate) enum MessagePart {
    Text(String),
    Mention(MentionFragment),
    Emote { text: String, emote: EmoteReference },
    Cheer(String),
}

#[derive(Debug)]
pub(crate) struct EmoteReference {
    pub id: String,
    pub set_id: String,
    pub owner_id: String,
    pub formats: Vec<String>,
}

impl MessagePart {
    fn text(&self) -> &str {
        match self {
            Self::Text(text) | Self::Cheer(text) | Self::Emote { text, .. } => text,
            Self::Mention(mention) => &mention.text,
        }
    }
}

#[derive(Default)]
pub(crate) struct ParsedMessage {
    pub(crate) fragments: Vec<Fragment>,
    pub(crate) non_prose_ranges: Vec<Range<usize>>,
}

pub struct Parser {}

impl Parser {
    #[cfg(test)]
    pub fn parse(message: String, cache: &dyn EmoteCacheTrait) -> Vec<Fragment> {
        Self::parse_message(&message, &[], cache).fragments
    }

    pub(crate) fn parse_message(
        message: &str,
        upstream: &[MessagePart],
        cache: &dyn EmoteCacheTrait,
    ) -> ParsedMessage {
        let start_time = std::time::Instant::now();
        let mut parsed = ParsedMessage::default();
        let reconstructed: String = upstream.iter().map(MessagePart::text).collect();
        let mut start = 0;
        if reconstructed == message {
            let mut offset = 0;
            for fragment in upstream {
                let end = offset + fragment.text().len();
                match fragment {
                    MessagePart::Mention(mention) => {
                        Self::parse_mentions(&message[start..offset], start, cache, &mut parsed);
                        parsed.fragments.push(Fragment::Mention(mention.clone()));
                        start = end;
                    }
                    MessagePart::Emote { .. } | MessagePart::Cheer(_) => {
                        parsed.non_prose_ranges.push(offset..end);
                    }
                    MessagePart::Text(_) => {}
                }
                offset = end;
            }
        }
        Self::parse_mentions(&message[start..], start, cache, &mut parsed);
        for (index, fragment) in parsed.fragments.iter_mut().enumerate() {
            let position = match fragment {
                Fragment::Text(f) => &mut f.index,
                Fragment::Emote(f) => &mut f.index,
                Fragment::Cheer(f) => &mut f.index,
                Fragment::Mention(f) => &mut f.index,
            };
            *position = index as u64;
        }
        let emote_hits = parsed
            .fragments
            .iter()
            .filter(|fragment| matches!(fragment, Fragment::Emote(_)))
            .count();
        let duration = start_time.elapsed();
        let providers = cache.providers();
        trace!(
            msg = %message,
            msg_len = message.len(),
            providers = ?providers,
            fragments = parsed.fragments.len(),
            emote_hits,
            duration_ms = crate::logging::duration_ms(duration),
            "parsed message into fragments",
        );
        crate::logging::record_chat_parse(
            message.len(),
            providers,
            parsed.fragments.len(),
            duration,
            emote_hits,
        );
        parsed
    }

    fn parse_mentions(
        message: &str,
        message_offset: usize,
        cache: &dyn EmoteCacheTrait,
        parsed: &mut ParsedMessage,
    ) {
        let mut start = 0;
        for (offset, ch) in message.char_indices() {
            if ch != '@' || offset < start {
                continue;
            }
            let before = message[..offset].chars().next_back();
            if before.is_some_and(|c| !c.is_whitespace() && !"([{<\"',;:!?".contains(c)) {
                continue;
            }
            let token = message[..offset]
                .rsplit(char::is_whitespace)
                .next()
                .unwrap_or("");
            let token = token.trim_start_matches(['(', '[', '{', '<', '\'', '"']);
            if token.contains("://") || token.to_ascii_lowercase().starts_with("www.") {
                continue;
            }
            let login_len = message[offset + 1..]
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                .count();
            let end = offset + 1 + login_len;
            if login_len == 0
                || message[end..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric())
            {
                continue;
            }
            Self::parse_emotes(
                &message[start..offset],
                message_offset + start,
                cache,
                parsed,
            );
            parsed.fragments.push(Fragment::Mention(MentionFragment {
                index: 0,
                text: message[offset..end].to_owned(),
                login: message[offset + 1..end].to_ascii_lowercase(),
                user_id: None,
                display_name: None,
            }));
            start = end;
        }
        Self::parse_emotes(&message[start..], message_offset + start, cache, parsed);
    }

    fn parse_emotes(
        message: &str,
        message_offset: usize,
        cache: &dyn EmoteCacheTrait,
        parsed: &mut ParsedMessage,
    ) {
        let mut current = String::new();
        let mut word = String::new();

        let mut resolve_word = |end: usize, word: &mut String, current: &mut String| {
            if word.is_empty() {
                return;
            }
            if let Some(emote) = cache.get_emote(word.as_str()) {
                trace!("found emote: {}", word);
                if !current.is_empty() {
                    parsed.fragments.push(Fragment::Text(TextFragment {
                        index: 0,
                        text: std::mem::take(current),
                    }));
                }
                parsed
                    .fragments
                    .push(Fragment::Emote(EmoteFragment { index: 0, emote }));
                let end = message_offset + end;
                parsed.non_prose_ranges.push(end - word.len()..end);
            } else {
                current.push_str(word);
            }
            word.clear();
        };

        for (offset, ch) in message.char_indices() {
            if ch.is_alphanumeric() {
                word.push(ch);
            } else {
                resolve_word(offset, &mut word, &mut current);
                current.push(ch);
            }
        }
        resolve_word(message.len(), &mut word, &mut current);

        if !current.is_empty() {
            parsed.fragments.push(Fragment::Text(TextFragment {
                index: 0,
                text: current,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use tracing::warn;

    use crate::emote::cache::EmoteCache;

    use super::*;

    pub struct NoneCache {
        pub scope: String,
        pub provider: String,
    }

    impl NoneCache {
        pub fn new(scope: String) -> Self {
            NoneCache {
                scope,
                provider: "NoneCache".to_owned(),
            }
        }
    }

    impl EmoteCacheTrait for NoneCache {
        fn name(&self) -> String {
            format!("{}:{}", self.provider.clone(), self.scope.clone())
        }

        fn providers(&self) -> Vec<String> {
            vec![]
        }

        fn set_emote(&self, name: String, _emote: Emote) {
            warn!(name, "setting a value in none cache");
        }

        fn get_emote(&self, name: &str) -> Option<Arc<Emote>> {
            warn!(name, "getting value in a none cache");
            None
        }

        fn has_emote(&self, _name: &str) -> bool {
            false
        }

        fn search_emotes(&self, _query: &str, _limit: usize) -> Vec<Arc<Emote>> {
            vec![]
        }
    }

    #[test]
    fn test_parse_message_empty_cache() {
        let emote_cache = NoneCache::new("test_parse_message_empty_cache".to_string());

        let msg = "this is a test message LUL with only twitch emotes".to_string();
        assert_eq!(
            Parser::parse(msg.clone(), &emote_cache),
            vec![Fragment::Text(TextFragment {
                index: 0,
                text: msg.clone()
            })]
        );
    }

    #[test]
    fn test_parse_single_word_empty_cache() {
        let emote_cache = NoneCache::new("test_parse_single_word_empty_cache".to_string());

        let msg = "test".to_string();
        assert_eq!(
            Parser::parse(msg.clone(), &emote_cache),
            vec![Fragment::Text(TextFragment {
                index: 0,
                text: msg.clone()
            })]
        );
    }

    #[test]
    fn test_parse_single_emote_with_cache() {
        let emote_cache = EmoteCache::new(
            "test_simple_emote_cache".to_string(),
            "TestProvider".to_string(),
        );

        let msg = "LUL".to_string();
        let emote = Emote {
            id: "1234".to_string(),
            name: "LUL".to_string(),
            ..Default::default()
        };

        emote_cache.set_emote(emote.name.clone(), emote.clone());

        assert_eq!(
            Parser::parse(msg.clone(), &emote_cache),
            vec![Fragment::Emote(EmoteFragment {
                index: 0,
                emote: Arc::new(emote.clone())
            })]
        );
    }

    #[test]
    fn test_simple_emote_cache() {
        let emote_cache = EmoteCache::new(
            "test_simple_emote_cache".to_string(),
            "TestProvider".to_string(),
        );

        let msg = "this is a test message LUL with only twitch emotes".to_string();
        let emote = Emote {
            id: "1234".to_string(),
            name: "LUL".to_string(),
            ..Default::default()
        };

        emote_cache.set_emote(emote.name.clone(), emote.clone());

        assert_eq!(
            Parser::parse(msg.clone(), &emote_cache),
            vec![
                Fragment::Text(TextFragment {
                    index: 0,
                    text: "this is a test message ".to_string(),
                }),
                Fragment::Emote(EmoteFragment {
                    index: 1,
                    emote: Arc::new(emote.clone())
                }),
                Fragment::Text(TextFragment {
                    index: 2,
                    text: " with only twitch emotes".to_string(),
                })
            ]
        );
    }

    fn cache_with(name: &str) -> (EmoteCache, Arc<Emote>) {
        let cache = EmoteCache::new("test".to_string(), "TestProvider".to_string());
        let emote = Emote {
            id: format!("id-{}", name),
            name: name.to_string(),
            ..Default::default()
        };
        cache.set_emote(emote.name.clone(), emote);
        let shared = cache.get_emote(name).unwrap();
        (cache, shared)
    }

    #[test]
    fn test_parse_empty_message() {
        let cache = NoneCache::new("test".to_string());
        assert_eq!(Parser::parse(String::new(), &cache), vec![]);
    }

    #[test]
    fn test_parse_emote_followed_by_punctuation() {
        let (cache, emote) = cache_with("LUL");
        assert_eq!(
            Parser::parse("LUL!".to_string(), &cache),
            vec![
                Fragment::Emote(EmoteFragment {
                    index: 0,
                    emote: emote.clone(),
                }),
                Fragment::Text(TextFragment {
                    index: 1,
                    text: "!".to_string(),
                }),
            ]
        );
    }

    #[test]
    fn test_parse_two_adjacent_emotes() {
        let (cache, emote) = cache_with("LUL");
        assert_eq!(
            Parser::parse("LUL LUL".to_string(), &cache),
            vec![
                Fragment::Emote(EmoteFragment {
                    index: 0,
                    emote: emote.clone(),
                }),
                Fragment::Text(TextFragment {
                    index: 1,
                    text: " ".to_string(),
                }),
                Fragment::Emote(EmoteFragment {
                    index: 2,
                    emote: emote.clone(),
                }),
            ]
        );
    }

    #[test]
    fn test_parse_unicode_message_without_emotes() {
        // is_alphanumeric is Unicode-aware in Rust; CJK + accents stay in the text fragment.
        let cache = NoneCache::new("test".to_string());
        let msg = "你好 héllo wörld".to_string();
        assert_eq!(
            Parser::parse(msg.clone(), &cache),
            vec![Fragment::Text(TextFragment {
                index: 0,
                text: msg,
            })]
        );
    }

    fn fragment_text(fragment: &Fragment) -> &str {
        match fragment {
            Fragment::Text(f) => &f.text,
            Fragment::Mention(f) => &f.text,
            Fragment::Cheer(f) => &f.text,
            Fragment::Emote(f) => &f.emote.name,
        }
    }

    #[test]
    fn mentions_preserve_text_boundaries_and_coexist_with_emotes() {
        let (cache, _) = cache_with("Maya");
        let text = "你好 (@MaYa_2), @Maya! Maya @MaYa_2\nname@example.com https://example.com/(@url) www.example.com/(@web) @@bad @é @valid世界";
        let fragments = Parser::parse(text.into(), &cache);
        assert_eq!(
            fragments.iter().map(fragment_text).collect::<String>(),
            text
        );
        let mentions: Vec<_> = fragments
            .iter()
            .filter_map(|f| {
                if let Fragment::Mention(f) = f {
                    Some((f.text.as_str(), f.login.as_str()))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            mentions,
            [
                ("@MaYa_2", "maya_2"),
                ("@Maya", "maya"),
                ("@MaYa_2", "maya_2")
            ]
        );
        assert_eq!(
            fragments
                .iter()
                .filter(|f| matches!(f, Fragment::Emote(_)))
                .count(),
            1
        );
    }

    #[test]
    fn non_prose_ranges_follow_original_byte_offsets_across_mentions() {
        use twitch_api::eventsub::channel::chat::Message;

        let cache = EmoteCache::new("test".into(), "chat".into());
        cache.set_emote(
            "Maya".into(),
            Emote {
                name: "Maya".into(),
                ..Default::default()
            },
        );
        let message: Message = serde_json::from_value(serde_json::json!({
            "text": "é Cheers100 @MaYa Maya",
            "fragments": [
                { "type": "text", "text": "é " },
                { "type": "cheermote", "text": "Cheers100", "cheermote": {
                    "prefix": "Cheers", "bits": 100, "tier": 100
                }},
                { "type": "text", "text": " " },
                { "type": "mention", "text": "@MaYa", "mention": {
                    "user_id": "123", "user_login": "maya", "user_name": "Maya"
                }},
                { "type": "text", "text": " Maya" }
            ]
        }))
        .unwrap();

        let parts = crate::eventsub::ingress::normalize_parts(message.fragments);
        let parsed = Parser::parse_message(&message.text, &parts, &cache);
        assert_eq!(
            parsed
                .non_prose_ranges
                .iter()
                .map(|range| &message.text[range.clone()])
                .collect::<Vec<_>>(),
            ["Cheers100", "Maya"]
        );
        assert_eq!(
            parsed
                .fragments
                .iter()
                .map(fragment_text)
                .collect::<String>(),
            message.text
        );
    }

    #[test]
    fn twitch_mentions_keep_identity_and_invalid_fragment_spans_fall_back_to_text() {
        use twitch_api::eventsub::channel::chat::Message;
        let cache = NoneCache::new("mentions".into());
        let message: Message = serde_json::from_value(serde_json::json!({
            "text": "Hi @MaYa!", "fragments": [
                { "type": "text", "text": "Hi " },
                { "type": "mention", "text": "@MaYa", "mention": {
                    "user_id": "123", "user_login": "maya", "user_name": "마야"
                }},
                { "type": "text", "text": "!" }
            ]
        }))
        .unwrap();
        let parts = crate::eventsub::ingress::normalize_parts(message.fragments);
        let fragments = Parser::parse_message(&message.text, &parts, &cache).fragments;
        let Fragment::Mention(mention) = &fragments[1] else {
            panic!("expected mention")
        };
        assert_eq!(mention.user_id.as_deref(), Some("123"));
        assert_eq!(mention.display_name.as_deref(), Some("마야"));
        assert_eq!(mention.text, "@MaYa");
        assert_eq!(mention.index, 1);
        let fallback = Parser::parse_message("Other @MaYa", &parts, &cache).fragments;
        assert_eq!(
            fallback.iter().map(fragment_text).collect::<String>(),
            "Other @MaYa"
        );
        assert!(matches!(&fallback[1], Fragment::Mention(f) if f.user_id.is_none()));
        assert_eq!(
            crate::types::translation_input_from_fragments(&fragments).as_deref(),
            Some("Hi @MaYa!")
        );
    }
}
