/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::process::Child;

use crossbeam_channel::{Receiver, Select};
use log::{debug, warn};
use profile_traits::mem::{ProfilerChan, ProfilerMsg};
use servo_base::generic_channel::SendError;
use servo_base::id::ScriptEventLoopId;

pub enum Process {
    Unsandboxed(Child),
    Sandboxed(u32),
}

impl Process {
    fn pid(&self) -> u32 {
        match self {
            Self::Unsandboxed(child) => child.id(),
            Self::Sandboxed(pid) => *pid,
        }
    }

    /// Reap the process and describe how it exited, so the constellation can
    /// attribute an unexpected death to the right script event loop.
    pub fn wait(&mut self) -> String {
        match self {
            Self::Unsandboxed(child) => match child.wait() {
                Ok(status) => format!("exit status: {status}"),
                Err(error) => format!("wait failed: {error}"),
            },
            Self::Sandboxed(_pid) => {
                // TODO: use nix::waitpid() on supported platforms.
                warn!("wait() is not yet implemented for sandboxed processes.");
                "exit status unknown for sandboxed process".to_string()
            },
        }
    }
}

type ProcessReceiver = Receiver<Result<(), SendError>>;

pub(crate) struct ProcessManager {
    processes: Vec<(Process, ProcessReceiver, Option<ScriptEventLoopId>)>,
    mem_profiler_chan: ProfilerChan,
}

impl ProcessManager {
    pub fn new(mem_profiler_chan: ProfilerChan) -> Self {
        Self {
            processes: vec![],
            mem_profiler_chan,
        }
    }

    pub fn add(
        &mut self,
        receiver: ProcessReceiver,
        process: Process,
        event_loop_id: Option<ScriptEventLoopId>,
    ) {
        debug!("Adding process pid={}", process.pid());
        self.processes.push((process, receiver, event_loop_id));
    }

    pub fn register<'a>(&'a self, select: &mut Select<'a>) {
        for (_, receiver, _) in &self.processes {
            select.recv(receiver);
        }
    }

    pub fn receiver_at(&self, index: usize) -> &ProcessReceiver {
        let (_, receiver, _) = &self.processes[index];
        receiver
    }

    /// Removes the process and reports which script event loop it hosted and how
    /// it exited. The lifeline firing means the process is gone; whether that loss
    /// is a crash depends on whether live pipelines still depend on the event
    /// loop, which only the constellation knows — hence returning the id instead
    /// of deciding here.
    #[servo_tracing::instrument(skip_all)]
    pub fn remove(&mut self, index: usize) -> Option<(ScriptEventLoopId, String)> {
        let (mut process, _, event_loop_id) = self.processes.swap_remove(index);
        debug!("Removing process pid={}", process.pid());
        // Unregister this process system memory profiler
        self.mem_profiler_chan
            .send(ProfilerMsg::UnregisterReporter(format!(
                "system-content-{}",
                process.pid()
            )));
        let exit_status = process.wait();
        event_loop_id.map(|id| (id, exit_status))
    }
}
