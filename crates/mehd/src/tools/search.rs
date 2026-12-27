use super::{Answer, everyone, give_it_again};
use crate::{
    formatting::{error_string, relative_time},
    local_device::LocalDevice,
    names, now_ms,
    problem::Problem,
};
use meh_link::{
    api::{ask, threads::SearchThreads},
    search::By,
};
use meh_proto::id::{ProjectId, ThreadId};

pub async fn search(
    local_device: &LocalDevice,
    own: ThreadId,
    project: ProjectId,
    words: String,
    file: Option<String>,
) -> Answer {
    let has_file = file.as_ref().is_some_and(|file| !file.trim().is_empty());
    if !has_file && !words.contains(char::is_alphanumeric) {
        return Err(Problem::usage("give a word or a file to look for"));
    }
    let search = SearchThreads {
        words,
        project: Some(project),
        file,
    };
    let found = local_device.ask(ask::Search { search }).await?;
    let all = everyone(local_device, own, project).await?.all;
    let hits = found.hits.iter().filter(|hit| hit.thread != own);
    let mut lines: Vec<_> = hits
        .filter_map(|hit| {
            let thread = all.iter().find(|thread| thread.id == hit.thread)?;
            let (name, title) = (names::name(&all, thread), &thread.summary().title);
            let (best, now) = (&hit.best, now_ms());
            let (when, at, line) = (relative_time(best.at_ms, now), best.seq, &best.line);
            let by = match best.by {
                By::Thread => ", from another thread",
                _ => "",
            };
            Some(format!("{name} \"{title}\", {when}, at {at}{by}: {line}"))
        })
        .collect();
    if lines.is_empty() {
        lines.push("Nothing found.".to_owned());
    } else {
        lines.extend(give_it_again(local_device, own, project).map_err(error_string)?);
    }
    let devices = local_device.state().devices;
    let silent = found.no_answer.iter().filter_map(|id| devices.get(id));
    let silent: Vec<_> = silent.map(|device| device.name.as_str()).collect();
    if !silent.is_empty() {
        lines.push(format!(
            "Not searched, as they're offline or didn't answer: {}",
            silent.join(", ")
        ));
    }
    Ok(lines.join("\n"))
}
