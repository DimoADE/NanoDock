//! Background quota & local agent polling loop for [`crate::service::AiHubService`].

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::adapter::AiAccountConfig;
use crate::service::ServiceInner;

pub(crate) fn background_worker_loop(inner: &ServiceInner) {
    let mut last_quota_poll: Option<Instant> = None;
    let mut last_agent_poll: Option<Instant> = None;

    while inner.running.load(Ordering::Acquire) {
        let policy = *inner.policy.lock().unwrap_or_else(|e| e.into_inner());

        let (need_discover, do_all, specific_ids) = {
            let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let periodic_due = (!st.accounts.is_empty() || inner.auto_discover_local)
                && last_quota_poll.is_none_or(|t| t.elapsed() >= policy.quota_poll_interval);
            let do_all = st.pending_refresh_all || periodic_due;
            st.pending_refresh_all = false;
            let specific_ids = std::mem::take(&mut st.pending_refresh_accounts);
            let need_discover = do_all && inner.auto_discover_local;
            (need_discover, do_all, specific_ids)
        };

        if need_discover {
            let _ = inner.sync_discovered_local_accounts();
        }

        if do_all {
            let all_accounts = {
                let st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                st.accounts.clone()
            };
            if !all_accounts.is_empty() {
                let _ = inner.refresh_accounts_list(all_accounts);
            }
            last_quota_poll = Some(Instant::now());
        } else if !specific_ids.is_empty() {
            let targets: Vec<AiAccountConfig> = {
                let st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                st.accounts
                    .iter()
                    .filter(|a| specific_ids.iter().any(|id| id == &a.account_id))
                    .cloned()
                    .collect()
            };
            if !targets.is_empty() {
                let _ = inner.refresh_accounts_list(targets);
            }
        }

        if last_agent_poll.is_none_or(|t| t.elapsed() >= policy.agent_poll_interval) {
            let _ = inner.poll_agents_once();
            last_agent_poll = Some(Instant::now());
        }

        let guard = inner.state.lock().unwrap_or_else(|e| e.into_inner());
        if !inner.running.load(Ordering::Acquire) {
            break;
        }
        if guard.pending_refresh_all || !guard.pending_refresh_accounts.is_empty() {
            continue;
        }
        let wait_dur = policy.agent_poll_interval.min(Duration::from_secs(2));
        let _ = inner.wake_cond.wait_timeout(guard, wait_dur);
    }
}
