//! Recording Notch Island host for GPUI window integration tests.

use super::{NotchIslandEvent, NotchIslandHost, NotchIslandSnapshot};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone)]
pub(crate) struct FakeNotchIslandHost {
    pub published: Rc<RefCell<Vec<NotchIslandSnapshot>>>,
    pub shutdown_count: Rc<Cell<usize>>,
    events: async_channel::Sender<NotchIslandEvent>,
}

impl FakeNotchIslandHost {
    pub fn new(events: async_channel::Sender<NotchIslandEvent>) -> Self {
        Self {
            published: Rc::default(),
            shutdown_count: Rc::default(),
            events,
        }
    }

    pub fn emit(&self, event: NotchIslandEvent) {
        self.events
            .try_send(event)
            .expect("test notch island event receiver is alive");
    }

    pub fn latest(&self) -> Option<NotchIslandSnapshot> {
        self.published.borrow().last().cloned()
    }

    pub fn publish_count(&self) -> usize {
        self.published.borrow().len()
    }

    pub fn shutdowns(&self) -> usize {
        self.shutdown_count.get()
    }
}

impl NotchIslandHost for FakeNotchIslandHost {
    fn publish(&mut self, snapshot: &NotchIslandSnapshot) {
        self.published.borrow_mut().push(snapshot.clone());
    }

    fn shutdown(&mut self) {
        self.shutdown_count.set(self.shutdown_count.get() + 1);
    }
}
