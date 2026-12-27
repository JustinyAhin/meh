use crate::gateway::{Gateway, Result, components::skills, shared::access::WorkerCaller};

pub async fn skill_files(gateway: Gateway, caller: WorkerCaller, sum: String) -> Result<Vec<u8>> {
    skills::skill_for(gateway, caller, sum).await
}
