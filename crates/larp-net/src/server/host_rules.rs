//! Admission policy, installed under the same lock as the join snapshot.
use super::{Server, ServerMsg, hub};
use std::collections::BTreeSet;

#[derive(Clone, Default)]
pub struct HostRules {
    welcome: String,
    words: BTreeSet<String>,
    enabled: bool,
    block_player_impacts: bool,
}

// Keep word boundaries: don't silently turn a fragment into a substring rule.
fn folded(word: &str) -> String {
    let mut key = String::new();
    for c in word.chars() {
        let c = match c.to_ascii_lowercase() {
            '0' => 'o', '1' => 'i', '3' => 'e', '4' => 'a',
            '5' => 's', '7' => 't', '8' => 'b', '9' => 'g',
            c => c,
        };
        if !key.ends_with(c) { key.push(c); }
    }
    key
}

impl HostRules {
    pub fn with_block_player_impacts(mut self, block: bool) -> Self {
        self.block_player_impacts = block;
        self
    }

    pub fn blocks_player_impacts(&self) -> bool {
        self.block_player_impacts
    }

    pub(super) fn refuses_impact(&self, target: super::EntityRef) -> bool {
        self.block_player_impacts && matches!(target, super::EntityRef::Player(_))
    }

    pub fn new(template: &str, file: &str, enabled: bool) -> Result<Self, String> {
        let mut words = BTreeSet::new();
        if enabled {
            for line in file.trim_start_matches('\u{feff}').lines() {
                let word = line.split('#').next().unwrap_or_default().trim();
                if word.is_empty() { continue; }
                if word.len() > 32 || !word.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return Err("Use one word of up to 32 letters or digits per line in names.txt.".into());
                }
                words.insert(folded(word));
            }
        }
        let odd = |c: char| c.is_control() || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if template.chars().count() > 160 || template.chars().any(odd) {
            return Err("welcome must be one line of up to 160 characters.".into());
        }
        Ok(Self { welcome: template.trim().into(), words, enabled, block_player_impacts: false })
    }

    pub(super) fn blocks(&self, name: &str) -> bool {
        !self.words.is_empty() && name.split(|c: char| !c.is_alphanumeric())
            .any(|word| !word.is_empty() && self.words.contains(&folded(word)))
    }

    pub(super) fn greeting(&self, name: &str) -> Option<ServerMsg> {
        if self.welcome.is_empty() { return None; }
        let safe: String = name.chars().filter(|&c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-'))
            .take(32).collect();
        let who = if safe.trim().is_empty() { "player" } else { safe.trim() };
        let text: String = self.welcome.replace("{name}", who).chars().take(200).collect();
        Some(ServerMsg::Event {
            name: "chat:add".into(),
            args: vec![serde_json::json!({"kind":"system", "text":text})],
        })
    }

    fn summary(&self) -> String {
        let on = |value: bool| if value { "on" } else { "off" };
        format!("welcome: {}; name_filter: {} ({} words)", on(!self.welcome.is_empty()),
            on(self.enabled), self.words.len())
    }
}

impl Server {
    /// Count under the admission lock: pending players reserve places too.
    pub fn occupied_slots(&self) -> usize {
        hub(&self.hub).peers.len()
    }

    pub fn rules_summary(&self) -> String {
        let h = hub(&self.hub);
        format!("{}; block_player_impacts: {}", h.rules.summary(), h.rules.blocks_player_impacts())
    }

    pub fn replace_rules(&self, next: HostRules) -> String {
        let mut h = hub(&self.hub);
        let block = h.rules.blocks_player_impacts();
        let changed = block != next.blocks_player_impacts();
        let previous = std::mem::replace(&mut h.rules, next.with_block_player_impacts(block));
        drop(h);
        let mut summary = self.rules_summary();
        if changed { summary.push_str("; restart to change block_player_impacts"); }
        drop(previous);
        summary
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_impact_respects_the_initial_choice_and_leaves_objects_alone() {
        use super::super::EntityRef;
        assert!(!HostRules::default().refuses_impact(EntityRef::Player(1)));
        for block in [true, false] {
            let policy = HostRules::default().with_block_player_impacts(block);
            assert_eq!(policy.refuses_impact(EntityRef::Player(1)), block);
            assert!(!policy.refuses_impact(EntityRef::Object(1)));
        }
    }

    #[test]
    fn disabled_is_silent() {
        for policy in [HostRules::default(), HostRules::new(" ", "test", false).unwrap()] {
            assert!(!policy.blocks("test"));
            assert!(policy.greeting("test").is_none());
            assert_eq!(policy.summary(), "welcome: off; name_filter: off (0 words)");
        }
    }

    #[test]
    fn extra_words_are_not_substrings() {
        let policy = HostRules::new("", "\u{feff}TEST # comment\r\nt3st\n\n", true).unwrap();
        assert!(policy.blocks("x_T33ssT-2"));
        assert!(policy.blocks("tE5t"));
        assert!(!policy.blocks("contest"));
        assert!(!policy.blocks("testify"));
        assert_eq!(policy.summary(), "welcome: off; name_filter: on (1 words)");
        assert!(HostRules::new("", "two words", true).is_err());
        assert!(HostRules::new("", &"x".repeat(33), true).is_err());
    }

    #[test]
    fn bounded_private_chat_payload() {
        let policy = HostRules::new("Hi {name}", "", false).unwrap();
        let ServerMsg::Event { name, args } = policy.greeting("x%\n~<y>").unwrap() else { panic!() };
        assert_eq!(name, "chat:add");
        assert_eq!(args, vec![serde_json::json!({"kind":"system", "text":"Hi xy"})]);
        assert!(!policy.summary().contains("Hi"));
        assert!(HostRules::new("x\ny", "", false).is_err());
        for mark in ['\u{61c}', '\u{200e}', '\u{200f}', '\u{202e}', '\u{2066}'] {
            assert!(HostRules::new(&format!("x{mark}y"), "", false).is_err());
        }
        assert!(HostRules::new("Привет, مرحبا, 你好", "", false).is_ok());
        assert!(HostRules::new(&"ü".repeat(160), "", false).is_ok());
        assert!(HostRules::new(&"x".repeat(161), "", false).is_err());
        let many = HostRules::new(&"{name}".repeat(26), "", false).unwrap();
        let ServerMsg::Event { args, .. } = many.greeting(&"x".repeat(32)).unwrap() else { panic!() };
        assert_eq!(args[0]["text"].as_str().unwrap().len(), 200);
    }
}
