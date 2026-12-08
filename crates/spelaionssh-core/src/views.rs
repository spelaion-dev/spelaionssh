//! The views attached to one session: what each has been sent and has drawn, which of them
//! holds the session back, and which of them speaks to the program (ADR-004, ADR-005,
//! ADR-020). Owned by the session's actor; nothing here waits.

use std::sync::Arc;

use crate::output::RecentOutput;
use crate::screen::ScreenCopy;
use crate::session::{SessionState, TerminalSize, ViewId};
use crate::view::{InputOrigin, OutputBatch, ViewSink, over_high_water};

struct AttachedView {
    id: ViewId,
    sink: Arc<dyn ViewSink>,
    /// How far the view has drawn. It starts where its rebuild starts: nothing before was
    /// sent to it.
    acknowledged: u64,
    /// Where its live stream starts: everything before is its rebuilt screen.
    live_from: u64,
    /// The size it last asked for, if it did.
    size: Option<TerminalSize>,
}

/// What a view that attaches is sent before the live stream, to rebuild its screen
/// (ADR-020): the recent output the session still holds, replayed as it was, for the view's
/// history; then the core's copy of the screen drawn on top.
struct Rebuild {
    batches: Vec<OutputBatch>,
    drawing: Vec<u8>,
    /// The offset of the first byte not in the rebuild: where the live stream starts.
    live_from: u64,
}

impl Rebuild {
    fn of(output: &RecentOutput, screen: &ScreenCopy) -> Self {
        Self {
            batches: output.replay(),
            drawing: screen.drawing(output),
            live_from: output.end(),
        }
    }
}

/// The views of one session, in the order they attached.
#[derive(Default)]
pub(crate) struct Views {
    list: Vec<AttachedView>,
    /// The speaking view of ADR-020.
    speaking: Option<ViewId>,
}

impl Views {
    /// Attaches `id`: it is sent the session's state, then its rebuilt screen, and from then
    /// on the live stream. It becomes the speaking view. `false` if it was gone already, and
    /// then it is not attached.
    pub(crate) fn attach(
        &mut self,
        id: ViewId,
        sink: Arc<dyn ViewSink>,
        state: &SessionState,
        output: &RecentOutput,
        screen: &ScreenCopy,
    ) -> bool {
        let rebuild = Rebuild::of(output, screen);
        if sink.state(state).is_err() {
            return false;
        }
        for batch in rebuild.batches {
            if sink.output(batch).is_err() {
                return false;
            }
        }
        if sink.screen(rebuild.drawing).is_err() {
            return false;
        }
        self.list.push(AttachedView {
            id,
            sink,
            acknowledged: output.start(),
            live_from: rebuild.live_from,
            size: None,
        });
        self.speaking = Some(id);
        true
    }

    /// Detaches `id`, if it is attached. If it was the speaking view, another speaks as
    /// ADR-020 says.
    pub(crate) fn detach(&mut self, id: ViewId) {
        self.list.retain(|view| view.id != id);
        if self.speaking == Some(id) {
            self.speaking = self.list.last().map(|view| view.id);
        }
    }

    /// Detaches every view, as the session ends. Returns their ids.
    pub(crate) fn detach_all(&mut self) -> Vec<ViewId> {
        self.speaking = None;
        self.list.drain(..).map(|view| view.id).collect()
    }

    /// `id` has drawn the output up to `offset`, of the `end` sent so far. An offset that
    /// goes back changes nothing; one past what was sent counts as all of it.
    pub(crate) fn acknowledge(&mut self, id: ViewId, offset: u64, end: u64) {
        if let Some(view) = self.get_mut(id) {
            view.acknowledged = view.acknowledged.max(offset.min(end));
        }
    }

    /// The person is in `id` now: it speaks.
    pub(crate) fn focus(&mut self, id: ViewId) {
        if self.list.iter().any(|view| view.id == id) {
            self.speaking = Some(id);
        }
    }

    /// Records the size `id` asked for. `false` if it is not attached.
    pub(crate) fn set_size(&mut self, id: ViewId, size: TerminalSize) -> bool {
        match self.get_mut(id) {
            Some(view) => {
                view.size = Some(size);
                true
            }
            None => false,
        }
    }

    /// The size `id` last asked for.
    pub(crate) fn size(&self, id: ViewId) -> Option<TerminalSize> {
        self.list
            .iter()
            .find(|view| view.id == id)
            .and_then(|view| view.size)
    }

    /// The speaking view of ADR-020, if any view is attached.
    pub(crate) fn speaking(&self) -> Option<ViewId> {
        self.speaking
    }

    /// Whether input from `origin` reaches the program, by ADR-020's rule of the speaking
    /// view. The command bar's and an agent's always do.
    pub(crate) fn may_speak(&self, origin: InputOrigin) -> bool {
        match origin {
            InputOrigin::View(id) => {
                self.speaking == Some(id)
                    && self
                        .list
                        .iter()
                        .any(|view| view.id == id && view.acknowledged >= view.live_from)
            }
            InputOrigin::CommandBar | InputOrigin::Agent => true,
        }
    }

    /// Whether the slowest view is so far behind `end` that the session must stop reading.
    /// With no view, never.
    pub(crate) fn held_back(&self, end: u64) -> bool {
        self.list
            .iter()
            .any(|view| over_high_water(end, view.acknowledged))
    }

    /// Sends `batch` to every view. Returns the views found gone, already detached.
    pub(crate) fn output(&mut self, batch: &OutputBatch) -> Vec<ViewId> {
        self.send(|sink| sink.output(batch.clone()).is_ok())
    }

    /// Sends the session's new state to every view. Returns the views found gone, already
    /// detached.
    pub(crate) fn state(&mut self, state: &SessionState) -> Vec<ViewId> {
        self.send(|sink| sink.state(state).is_ok())
    }

    /// No view is attached.
    pub(crate) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    fn send(&mut self, mut deliver: impl FnMut(&dyn ViewSink) -> bool) -> Vec<ViewId> {
        let gone: Vec<ViewId> = self
            .list
            .iter()
            .filter(|view| !deliver(view.sink.as_ref()))
            .map(|view| view.id)
            .collect();
        for id in &gone {
            self.detach(*id);
        }
        gone
    }

    fn get_mut(&mut self, id: ViewId) -> Option<&mut AttachedView> {
        self.list.iter_mut().find(|view| view.id == id)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::view::{HIGH_WATER_BYTES, ViewGone};

    /// What a view in memory was sent, in order.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Sent {
        State(SessionState),
        Output(OutputBatch),
        Screen(Vec<u8>),
    }

    /// The copy of a screen nothing was written to.
    fn blank() -> ScreenCopy {
        ScreenCopy::new(TerminalSize { cols: 80, rows: 24 })
    }

    #[derive(Default)]
    struct Memory {
        sent: Mutex<Vec<Sent>>,
        gone: Mutex<bool>,
    }

    impl Memory {
        fn sent(&self) -> Vec<Sent> {
            self.sent.lock().unwrap().clone()
        }
        fn close(&self) {
            *self.gone.lock().unwrap() = true;
        }
        fn push(&self, sent: Sent) -> Result<(), ViewGone> {
            if *self.gone.lock().unwrap() {
                return Err(ViewGone);
            }
            self.sent.lock().unwrap().push(sent);
            Ok(())
        }
    }

    impl ViewSink for Memory {
        fn output(&self, batch: OutputBatch) -> Result<(), ViewGone> {
            self.push(Sent::Output(batch))
        }
        fn state(&self, state: &SessionState) -> Result<(), ViewGone> {
            self.push(Sent::State(state.clone()))
        }
        fn screen(&self, drawing: Vec<u8>) -> Result<(), ViewGone> {
            self.push(Sent::Screen(drawing))
        }
    }

    fn view(n: u64) -> (ViewId, Arc<Memory>) {
        (ViewId(n), Arc::new(Memory::default()))
    }

    #[test]
    fn a_view_gets_the_state_then_the_buffer_then_the_screen_then_the_live_stream() {
        let mut output = RecentOutput::new(1024);
        let mut screen = blank();
        screen.feed(0, b"before");
        output.push(b"before");
        let mut views = Views::default();
        let (id, memory) = view(1);
        assert!(views.attach(
            id,
            memory.clone(),
            &SessionState::Connected,
            &output,
            &screen
        ));
        for batch in output.push(b"after") {
            assert!(views.output(&batch).is_empty());
        }
        assert_eq!(
            memory.sent(),
            [
                Sent::State(SessionState::Connected),
                Sent::Output(OutputBatch {
                    offset: 0,
                    bytes: b"before".to_vec()
                }),
                Sent::Screen(screen.drawing(&output)),
                Sent::Output(OutputBatch {
                    offset: 6,
                    bytes: b"after".to_vec()
                }),
            ]
        );
    }

    #[test]
    fn the_slowest_view_holds_the_session_back_and_no_view_holds_nothing() {
        let mut output = RecentOutput::new(4 * HIGH_WATER_BYTES as usize);
        let mut views = Views::default();
        let end = HIGH_WATER_BYTES;
        assert!(!views.held_back(end), "no view, keeps reading");
        let (fast, fast_sink) = view(1);
        let (slow, slow_sink) = view(2);
        views.attach(fast, fast_sink, &SessionState::Connected, &output, &blank());
        views.attach(slow, slow_sink, &SessionState::Connected, &output, &blank());
        output.push(&vec![b'x'; end as usize]);
        views.acknowledge(fast, end, end);
        assert!(views.held_back(end), "the slow one has drawn nothing");
        views.acknowledge(slow, end - HIGH_WATER_BYTES + 1, end);
        assert!(!views.held_back(end));
        views.detach(slow);
        views.acknowledge(fast, 0, end);
        assert!(!views.held_back(end), "an acknowledgement never goes back");
    }

    #[test]
    fn an_acknowledgement_past_what_was_sent_counts_as_what_was_sent() {
        let mut views = Views::default();
        let output = RecentOutput::new(16);
        let (id, sink) = view(1);
        views.attach(id, sink, &SessionState::Connected, &output, &blank());
        views.acknowledge(id, u64::MAX, 10);
        assert!(views.held_back(10 + HIGH_WATER_BYTES));
    }

    #[test]
    fn a_view_found_gone_is_detached_and_the_rest_go_on() {
        let output = RecentOutput::new(16);
        let mut views = Views::default();
        let (one, one_sink) = view(1);
        let (two, two_sink) = view(2);
        views.attach(
            one,
            one_sink.clone(),
            &SessionState::Connected,
            &output,
            &blank(),
        );
        views.attach(
            two,
            two_sink.clone(),
            &SessionState::Connected,
            &output,
            &blank(),
        );
        two_sink.close();
        let batch = OutputBatch {
            offset: 0,
            bytes: b"x".to_vec(),
        };
        assert_eq!(views.output(&batch), [two]);
        assert_eq!(one_sink.sent().len(), 3);
        // The one left speaks now.
        assert!(views.may_speak(InputOrigin::View(one)));
        let (three, three_sink) = view(3);
        three_sink.close();
        assert!(!views.attach(
            three,
            three_sink,
            &SessionState::Connected,
            &output,
            &blank()
        ));
        assert!(views.may_speak(InputOrigin::View(one)));
    }

    #[test]
    fn only_the_view_attached_last_speaks_until_another_is_focused() {
        let output = RecentOutput::new(16);
        let mut views = Views::default();
        let (one, one_sink) = view(1);
        let (two, two_sink) = view(2);
        views.attach(one, one_sink, &SessionState::Connected, &output, &blank());
        assert!(views.may_speak(InputOrigin::View(one)));
        views.attach(two, two_sink, &SessionState::Connected, &output, &blank());
        assert!(!views.may_speak(InputOrigin::View(one)));
        assert!(views.may_speak(InputOrigin::View(two)));
        views.focus(one);
        assert!(views.may_speak(InputOrigin::View(one)));
        assert!(!views.may_speak(InputOrigin::View(two)));
        // A view of another session, or none, never speaks; the command bar and agents do.
        views.focus(ViewId(9));
        assert!(views.may_speak(InputOrigin::View(one)));
        assert!(!views.may_speak(InputOrigin::View(ViewId(9))));
        assert!(views.may_speak(InputOrigin::CommandBar));
        assert!(views.may_speak(InputOrigin::Agent));
    }

    #[test]
    fn a_view_drawing_its_rebuilt_screen_does_not_speak_until_it_has_drawn_it() {
        let mut output = RecentOutput::new(1024);
        output.push(b"\x1b[6n replayed query");
        let mut views = Views::default();
        let (id, sink) = view(1);
        views.attach(id, sink, &SessionState::Connected, &output, &blank());
        let live_from = output.end();
        assert!(!views.may_speak(InputOrigin::View(id)));
        views.acknowledge(id, live_from - 1, output.end());
        assert!(!views.may_speak(InputOrigin::View(id)));
        views.acknowledge(id, live_from, output.end());
        assert!(views.may_speak(InputOrigin::View(id)));
    }

    #[test]
    fn a_detached_speaking_view_hands_over_to_the_one_attached_last() {
        let output = RecentOutput::new(16);
        let mut views = Views::default();
        for n in 1..=3 {
            let (id, sink) = view(n);
            views.attach(id, sink, &SessionState::Connected, &output, &blank());
        }
        views.focus(ViewId(1));
        views.detach(ViewId(1));
        assert!(views.may_speak(InputOrigin::View(ViewId(3))));
        assert!(!views.may_speak(InputOrigin::View(ViewId(2))));
        assert_eq!(views.detach_all(), [ViewId(2), ViewId(3)]);
        assert!(views.is_empty());
        assert!(!views.may_speak(InputOrigin::View(ViewId(3))));
    }

    #[test]
    fn a_view_s_size_is_kept_until_it_asks_for_another() {
        let output = RecentOutput::new(16);
        let mut views = Views::default();
        let (id, sink) = view(1);
        views.attach(id, sink, &SessionState::Connected, &output, &blank());
        assert_eq!(views.size(id), None);
        let size = TerminalSize {
            cols: 100,
            rows: 30,
        };
        assert!(views.set_size(id, size));
        assert_eq!(views.size(id), Some(size));
        assert!(!views.set_size(ViewId(2), size));
    }
}
