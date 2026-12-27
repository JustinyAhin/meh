use serde::{Deserialize, Serialize};

pub const FORMAT: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Question {
    pub title: String,
    pub text: String,
    pub is_experimental: bool,
    pub button: String,
    pub adds_an_agent: bool,
    pub extensions: Vec<Asked>,
    pub source: Option<Source>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asker: Option<Asker>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Asker {
    pub agent: String,
    pub thread_title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Asked {
    pub name: String,
    pub brings: Vec<Line>,
    pub may: Vec<Line>,
    pub runs: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub icon: String,
    pub words: String,
    pub more: Option<String>,
    pub is_new: bool,
    pub is_program: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub repository: String,
    pub detail: String,
    pub words: String,
    pub url: String,
}

pub const ICONS: [&str; 17] = [
    "app-window",
    "bot",
    "code-xml",
    "diff",
    "file-text",
    "key",
    "layout-dashboard",
    "log-in",
    "message-square",
    "network",
    "panel-right",
    "pencil",
    "plug",
    "send",
    "square-terminal",
    "terminal",
    "wrench",
];

impl Question {
    pub fn format(&self) -> u32 {
        let Self {
            title: _,
            text: _,
            is_experimental: _,
            button: _,
            adds_an_agent: _,
            extensions,
            source,
            asker,
        } = self;
        let extensions = extensions.iter().map(Asked::format);
        let source = source.iter().map(Source::format);
        let asker = asker.iter().map(Asker::format);
        let parts = extensions.chain(source).chain(asker);
        parts.fold(1, u32::max)
    }
}

impl Asker {
    fn format(&self) -> u32 {
        let Self {
            agent: _,
            thread_title: _,
        } = self;
        1
    }
}

impl Asked {
    fn format(&self) -> u32 {
        let Self {
            name: _,
            brings,
            may,
            runs: _,
        } = self;
        brings.iter().chain(may).map(Line::format).fold(1, u32::max)
    }
}

impl Line {
    fn format(&self) -> u32 {
        let Self {
            icon: _,
            words: _,
            more: _,
            is_new: _,
            is_program: _,
        } = self;
        1
    }
}

impl Source {
    fn format(&self) -> u32 {
        let Self {
            repository: _,
            detail: _,
            words: _,
            url: _,
        } = self;
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_question_without_an_asker_looks_as_it_did_and_a_newer_one_can_be_read() {
        let question = Question {
            title: "Add Toy?".to_owned(),
            button: "Add".to_owned(),
            ..Question::default()
        };
        let mut wire = json!({"title": "Add Toy?", "text": "", "is_experimental": false,
            "button": "Add", "adds_an_agent": false, "extensions": [], "source": null});
        assert_eq!(serde_json::to_value(&question).unwrap(), wire);
        wire["asker"] = json!({"agent": "Claude", "thread_title": "Fix it", "mood": "bored"});
        wire["script"] = json!("rm");
        let asker = Asker {
            agent: "Claude".to_owned(),
            thread_title: "Fix it".to_owned(),
        };
        let read: Question = serde_json::from_value(wire).unwrap();
        assert_eq!(read.asker, Some(asker));
    }

    #[test]
    fn this_version_can_show_every_part_there_is() {
        let line = Line::default();
        let question = Question {
            extensions: vec![Asked {
                brings: vec![line.clone()],
                may: vec![line],
                ..Asked::default()
            }],
            source: Some(Source::default()),
            asker: Some(Asker::default()),
            ..Question::default()
        };
        assert_eq!(question.format(), FORMAT);
        assert_eq!(Question::default().format(), 1);
    }
}
