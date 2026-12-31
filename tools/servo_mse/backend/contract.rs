use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    State,
    Type,
    Unsupported,
    NotFound,
    Quota,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Active,
    Update,
    End,
    Error,
    Abort,
}

pub type Notify = Arc<dyn Fn(Event) + Send + Sync>;

pub trait Source: Send + Sync {
    fn detach(&self);
    fn duration(&self) -> f64;
    fn set_duration(&self, seconds: f64) -> Result<(), Error>;
    fn add(&self, id: u32, mime: &str, notify: Notify) -> Result<Arc<dyn Buffer>, Error>;
    fn remove(&self, id: u32) -> Result<(), Error>;
    fn end(&self, error: u32) -> Result<(), Error>;
}

pub trait Buffer: Send + Sync {
    fn append(&self, bytes: Vec<u8>) -> Result<(), Error>;
    fn remove(&self, start: f64, end: f64) -> Result<(), Error>;
    fn abort(&self) -> Result<(), Error>;
    fn buffered(&self) -> Result<Vec<Range<f64>>, Error>;
    fn set_sequence(&self, sequence: bool) -> Result<(), Error>;
    fn set_offset(&self, seconds: f64) -> Result<(), Error>;
    fn set_window_start(&self, seconds: f64) -> Result<(), Error>;
    fn set_window_end(&self, seconds: f64) -> Result<(), Error>;
}
