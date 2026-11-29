use pipewhere_api::channels::Provider;
use pipewhere_api::mastodon::MastodonAdapter;
use pipewhere_api::runs::{Adapter, Commit, CommitResult, Preparation};
use pipewhere_api::threads::ThreadsAdapter;

/// Hands each step to its channel's provider.
pub struct Providers {
    pub mastodon: MastodonAdapter,
    pub threads: ThreadsAdapter,
}

impl Adapter for Providers {
    async fn prepare(&self, commit: &Commit) -> Preparation {
        match commit.provider {
            Provider::Mastodon => self.mastodon.prepare(commit).await,
            Provider::Threads => self.threads.prepare(commit).await,
        }
    }

    async fn commit(&self, commit: &Commit) -> CommitResult {
        match commit.provider {
            Provider::Mastodon => self.mastodon.commit(commit).await,
            Provider::Threads => self.threads.commit(commit).await,
        }
    }
}
