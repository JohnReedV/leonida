//! Transitions of the host copies of title memory between shader writes and
//! reads (`LEONIDA_BUFFER_STATES=1`; off by default), upstream VIctory #334
//! by way of klbf-lab ae89047.
//!
//! Without it a host copy rests in the common state and every use in a list
//! relies on implicit promotion, which allows a write or reads in one list,
//! not a write and then a read: the meshlet cull writes arguments and counts
//! that a later dispatch of the same list reads. With it each list tracks
//! the state of every host copy it uses ([`BufferStates`]), its prelude moves
//! each from common to its first state, a transition is recorded wherever
//! the use changes, and the list moves them back to common before it closes.
//! Off by default because a wrong barrier loses the device.

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::{HostList, transition};

/// Every read of a host copy of title memory (vertex, index, constant and
/// shader-resource data, indirect counts, the argument clamp's sources,
/// copies out of it).
pub(crate) const BUFFER_READ: u32 = D3D12_RESOURCE_STATE_GENERIC_READ.0 as u32;
/// Shader writes to a host copy of title memory.
pub(crate) const BUFFER_WRITE: u32 = D3D12_RESOURCE_STATE_UNORDERED_ACCESS.0 as u32;
/// A title's buffer copy into a host copy at its place in the list
/// (`host/place.rs`).
pub(crate) const BUFFER_COPY_DEST: u32 = D3D12_RESOURCE_STATE_COPY_DEST.0 as u32;

/// Whether host lists transition the host copies they use
/// (`LEONIDA_BUFFER_STATES=1`).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_on(std::env::var("LEONIDA_BUFFER_STATES").ok()))
}

fn switch_on(value: Option<String>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// The states of the host copies of title memory (buffers) one list uses,
/// by copy: the state it starts in and the one it is in now. A buffer is in
/// the common state between lists: the list's prelude moves it to its first
/// state and the list moves it back before it closes. A buffer a shader
/// writes and a later command reads is transitioned in between.
///
/// Within one command (a draw, a dispatch, an argument clamp, a copy) the
/// write state wins: a copy one command both writes and reads (one host
/// copy backs most of the title's buffers) stays writable, whatever order
/// the command's views are bound in.
///
/// shortcut: buffers read only through directly indexed heaps are not
/// tracked, and a command that both writes a buffer and reads it as
/// vertices, indices or counts reads them in the write state.
pub(crate) struct BufferStates<R> {
    /// First state, current state, the command that last wrote it.
    by_copy: std::collections::HashMap<usize, (u32, u32, Option<u64>, R)>,
    command: u64,
}

impl<R> Default for BufferStates<R> {
    fn default() -> Self {
        BufferStates {
            by_copy: std::collections::HashMap::new(),
            command: 0,
        }
    }
}

impl<R> BufferStates<R> {
    /// Uses from here on belong to the next command.
    pub(crate) fn next_command(&mut self) {
        self.command += 1;
    }

    /// The list uses `copy` (`resource`) in `wanted`: the state it leaves,
    /// if a transition must be recorded now. A first use records nothing:
    /// the prelude moves the buffer there.
    pub(crate) fn update(&mut self, copy: usize, resource: R, wanted: u32) -> Option<u32> {
        let command = self.command;
        let wrote = (wanted == BUFFER_WRITE).then_some(command);
        match self.by_copy.entry(copy) {
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert((wanted, wanted, wrote, resource));
                None
            }
            std::collections::hash_map::Entry::Occupied(mut o) => {
                let e = o.get_mut();
                if wrote.is_some() {
                    e.2 = wrote;
                } else if e.2 == Some(command) {
                    return None;
                }
                let before = std::mem::replace(&mut e.1, wanted);
                (before != wanted).then_some(before)
            }
        }
    }

    /// The prelude's transitions: each buffer from common to its first state.
    pub(crate) fn firsts(&self) -> impl Iterator<Item = (&R, u32)> {
        self.by_copy.values().map(|(first, _, _, r)| (r, *first))
    }

    /// The list's closing transitions: each buffer from its last state back
    /// to common.
    pub(crate) fn lasts(&self) -> impl Iterator<Item = (&R, u32)> {
        self.by_copy.values().map(|(_, last, _, r)| (r, *last))
    }

    pub(crate) fn clear(&mut self) {
        self.by_copy.clear();
    }
}

impl HostList {
    fn buffers(&self) -> std::sync::MutexGuard<'_, BufferStates<ID3D12Resource>> {
        self.buffers.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The uses of host copies that follow belong to a new command (draw,
    /// dispatch, argument clamp, copy): see [`BufferStates`].
    pub(crate) fn begin_command(&self) {
        if on() {
            self.buffers().next_command();
        }
    }

    /// Moves a host copy of title memory to `wanted` ([`BUFFER_READ`],
    /// [`BUFFER_WRITE`] or [`BUFFER_COPY_DEST`]) in this list: see
    /// [`BufferStates`]. Nothing without `LEONIDA_BUFFER_STATES`.
    pub(crate) fn buffer_state(&self, buffer: &ID3D12Resource, wanted: u32) {
        if !on() {
            return;
        }
        let mut buffers = self.buffers();
        let copy = buffer.as_raw() as usize;
        if let Some(before) = buffers.update(copy, buffer.clone(), wanted) {
            let barrier = transition(
                buffer,
                D3D12_RESOURCE_STATES(before as i32),
                D3D12_RESOURCE_STATES(wanted as i32),
            );
            // SAFETY: an open list and a buffer the list holds.
            unsafe { self.list.ResourceBarrier(&[barrier]) };
        }
    }

    /// For the prelude: each buffer the list uses from common to its first
    /// state.
    pub(super) fn buffers_first(&self) -> Vec<D3D12_RESOURCE_BARRIER> {
        if !on() {
            return Vec::new();
        }
        self.buffers()
            .firsts()
            .map(|(b, first)| {
                transition(b, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATES(first as i32))
            })
            .collect()
    }

    /// Before the list closes: the buffers it used back to common, where the
    /// next list's prelude expects them.
    pub(super) fn buffers_common(&self) {
        if !on() {
            return;
        }
        let back: Vec<D3D12_RESOURCE_BARRIER> = self
            .buffers()
            .lasts()
            .filter(|&(_, last)| last != D3D12_RESOURCE_STATE_COMMON.0 as u32)
            .map(|(b, last)| {
                transition(b, D3D12_RESOURCE_STATES(last as i32), D3D12_RESOURCE_STATE_COMMON)
            })
            .collect();
        if !back.is_empty() {
            // SAFETY: an open list and buffers the list holds.
            unsafe { self.list.ResourceBarrier(&back) };
        }
    }

    /// At the list's reset.
    pub(super) fn buffers_clear(&self) {
        self.buffers().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_off_unless_set_to_1() {
        assert!(!switch_on(None));
        assert!(!switch_on(Some("0".into())));
        assert!(!switch_on(Some("yes".into())));
        assert!(switch_on(Some("1".into())));
    }

    #[test]
    fn buffer_states_transition_between_writes_and_reads() {
        let mut s = BufferStates::default();
        // First uses: the prelude's.
        assert_eq!(s.update(1, 'a', BUFFER_WRITE), None);
        assert_eq!(s.update(2, 'b', BUFFER_READ), None);
        assert_eq!(s.update(1, 'a', BUFFER_WRITE), None);
        s.next_command();
        assert_eq!(s.update(1, 'a', BUFFER_READ), Some(BUFFER_WRITE));
        assert_eq!(s.update(1, 'a', BUFFER_READ), None);
        s.next_command();
        assert_eq!(s.update(1, 'a', BUFFER_WRITE), Some(BUFFER_READ));
        let sorted = |mut v: Vec<(char, u32)>| {
            v.sort_unstable();
            v
        };
        let firsts = sorted(s.firsts().map(|(r, f)| (*r, f)).collect());
        assert_eq!(firsts, [('a', BUFFER_WRITE), ('b', BUFFER_READ)]);
        let lasts = sorted(s.lasts().map(|(r, l)| (*r, l)).collect());
        assert_eq!(lasts, [('a', BUFFER_WRITE), ('b', BUFFER_READ)]);
        s.clear();
        assert_eq!(s.firsts().count(), 0);
    }

    /// One command that writes a copy and reads it: the write state wins
    /// whichever is bound first; the next command reads again.
    #[test]
    fn buffer_states_keep_a_command_writing() {
        let mut s = BufferStates::default();
        s.next_command();
        assert_eq!(s.update(1, 'a', BUFFER_WRITE), None);
        assert_eq!(s.update(1, 'a', BUFFER_READ), None);
        s.next_command();
        assert_eq!(s.update(1, 'a', BUFFER_READ), Some(BUFFER_WRITE));
        assert_eq!(s.update(1, 'a', BUFFER_WRITE), Some(BUFFER_READ));
        assert_eq!(s.update(1, 'a', BUFFER_READ), None);
        s.next_command();
        assert_eq!(s.update(1, 'a', BUFFER_READ), Some(BUFFER_WRITE));
        let lasts: Vec<_> = s.lasts().map(|(r, l)| (*r, l)).collect();
        assert_eq!(lasts, [('a', BUFFER_READ)]);
    }

    /// A copy into a host copy at its place in the list, read by the next
    /// command and copied into again by the one after.
    #[test]
    fn buffer_states_move_between_copies_and_reads() {
        let mut s = BufferStates::default();
        s.next_command();
        assert_eq!(s.update(1, 'a', BUFFER_COPY_DEST), None);
        s.next_command();
        assert_eq!(s.update(1, 'a', BUFFER_READ), Some(BUFFER_COPY_DEST));
        s.next_command();
        assert_eq!(s.update(1, 'a', BUFFER_COPY_DEST), Some(BUFFER_READ));
        let firsts: Vec<_> = s.firsts().map(|(r, f)| (*r, f)).collect();
        assert_eq!(firsts, [('a', BUFFER_COPY_DEST)]);
    }
}
