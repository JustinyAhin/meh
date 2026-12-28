use super::{GuardedAction, Prompt};
use meh_link::{
    api::{
        Index, Listed, Scope,
        permissions::{Asked, Asker, FORMAT, Question, Source},
    },
    build::hex,
    seen::on_one_line,
};
use meh_proto::id::ThreadId;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const LONGEST_TITLE: usize = 120;
const AN_AGENT: &str = "An agent";

pub fn sentence(words: &str) -> String {
    let words = words.trim();
    let mut rest = words.chars();
    let Some(first) = rest.next() else {
        return String::new();
    };
    let ends = if words.ends_with(['.', '?', '!']) {
        ""
    } else {
        "."
    };
    format!("{}{}{ends}", first.to_uppercase(), rest.as_str())
}

pub fn agent_name(index: &Index, listed: &Listed) -> String {
    let profile = index.state.profiles.get(&listed.summary.profile);
    let name = profile.map_or(AN_AGENT, |its| its.harness.short_name());
    on_one_line(name)
}

pub fn asker(index: &Index, thread: ThreadId) -> Asker {
    let listed = index.threads.get(&thread);
    let title = listed.map(|its| on_one_line(&its.summary.title));
    Asker {
        agent: listed.map_or_else(|| AN_AGENT.to_owned(), |its| agent_name(index, its)),
        thread_title: title
            .unwrap_or_default()
            .chars()
            .take(LONGEST_TITLE)
            .collect(),
    }
}

pub fn hash_of<A: GuardedAction>(values: &Value, prompt: &Prompt) -> String {
    hash(A::NAME, A::SCOPES, values, prompt)
}

pub fn hash(name: &str, scopes: &[Scope], values: &Value, prompt: &Prompt) -> String {
    let scopes: Vec<_> = scopes.iter().map(|its| its.name()).collect();
    let Prompt {
        title,
        doing: _,
        done: _,
        declined: _,
        question,
        basis,
    } = prompt;
    let all = json!([
        name,
        values,
        scopes,
        prompt.format(),
        title,
        question,
        basis
    ]);
    hex(Sha256::new_with_prefix(all.to_string()))
}

impl Prompt {
    pub fn asked_by(self, asker: Asker) -> Self {
        let question = Question {
            asker: Some(asker),
            ..self.question
        };
        Self { question, ..self }
    }

    pub fn format(&self) -> u32 {
        let Question {
            title: _,
            text: _,
            is_experimental: _,
            button: _,
            adds_an_agent: _,
            extensions,
            source,
            asker: _,
        } = &self.question;
        let extensions = extensions.iter().map(format_of_an_extension);
        let source = source.as_ref().map(format_of_a_source);
        extensions.chain(source).max().unwrap_or(FORMAT)
    }
}

fn format_of_an_extension(asked: &Asked) -> u32 {
    let Asked {
        name: _,
        brings: _,
        may: _,
        runs: _,
    } = asked;
    FORMAT
}

fn format_of_a_source(_: &Source) -> u32 {
    FORMAT
}
