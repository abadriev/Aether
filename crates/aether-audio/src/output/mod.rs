pub mod capture;
pub mod cpal_out;
pub mod device;

use std::sync::Arc;

use rtrb::Consumer;

use crate::command::StreamFormat;
use crate::error::AudioResult;
use crate::shared::RtShared;

/// Hardware or offline test audio output sink.
pub trait AudioOutput: Send {
    fn start(
        &mut self,
        consumer: Consumer<f32>,
        shared: Arc<RtShared>,
    ) -> AudioResult<StreamFormat>;
    fn stop(&mut self);
}
