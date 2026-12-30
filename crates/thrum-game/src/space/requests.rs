//! A read-only view can report the first invalid request, and nothing else.

use crate::Error;

pub(crate) trait Refuse: Send + Sync {
    fn refuse(&self, error: Error);
}
