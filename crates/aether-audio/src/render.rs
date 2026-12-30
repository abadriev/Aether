use std::path::Path;

use aether_domain::DspParams;

use crate::command::{ResampleQuality, StreamFormat};
use crate::decode::TrackDecoder;
use crate::decode::symphonia::SymphoniaTrackDecoder;
use crate::dsp::chain::FxChain;
use crate::error::AudioResult;
use crate::source::{DefaultSourceOpener, SourceOpener, SourceSpec};

/// Decodes a file directly to raw interleaved stereo `f32` samples (without DSP).
pub fn decode_file_raw(path: &Path) -> AudioResult<(StreamFormat, Vec<f32>)> {
    let opener = DefaultSourceOpener;
    let src = opener.open(&SourceSpec::File(path.to_path_buf()))?;
    let mut dec = SymphoniaTrackDecoder::open(src)?;
    let info = dec.info();
    let mut out = Vec::new();
    while dec.next_packet(&mut out)? > 0 {}
    Ok((
        StreamFormat {
            sample_rate: info.sample_rate,
            channels: 2,
        },
        out,
    ))
}

/// Offline deterministic render through `FxChain` — used by `aether-cli fx`, tests, and Stage 7 export.
pub fn render_file_with_fx(
    path: &Path,
    params: DspParams,
    target_sample_rate: Option<u32>,
) -> AudioResult<(StreamFormat, Vec<f32>)> {
    let opener = DefaultSourceOpener;
    let src = opener.open(&SourceSpec::File(path.to_path_buf()))?;
    let mut dec = SymphoniaTrackDecoder::open(src)?;
    let info = dec.info();
    let dst_rate = target_sample_rate.unwrap_or(info.sample_rate);

    let mut fx = FxChain::new(info.sample_rate, dst_rate, ResampleQuality::High)?;
    fx.apply_params(params, true)?;

    let mut pkt = Vec::with_capacity(8192);
    let mut out = Vec::new();
    while {
        pkt.clear();
        dec.next_packet(&mut pkt)? > 0
    } {
        fx.process(&pkt, &mut out, false)?;
    }
    fx.flush(&mut out, false)?;

    Ok((
        StreamFormat {
            sample_rate: dst_rate,
            channels: 2,
        },
        out,
    ))
}
