use std::io::{self, Read, Seek, SeekFrom};

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource as SymMediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};

use crate::decode::opus::OpusPacketDecoder;
use crate::decode::{DecodedInfo, TrackDecoder};
use crate::error::{AudioError, AudioResult};
use crate::source::MediaSource;

struct MediaSourceAdapter {
    inner: Box<dyn MediaSource>,
}

impl Read for MediaSourceAdapter {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Seek for MediaSourceAdapter {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

impl SymMediaSource for MediaSourceAdapter {
    fn is_seekable(&self) -> bool {
        self.inner.is_seekable()
    }
    fn byte_len(&self) -> Option<u64> {
        self.inner.byte_len()
    }
}

enum ActiveDecoder {
    Symphonia(Box<dyn AudioDecoder>),
    Opus(OpusPacketDecoder),
}

pub struct SymphoniaTrackDecoder {
    format: Box<dyn FormatReader>,
    track_id: u32,
    time_base: TimeBase,
    decoder: ActiveDecoder,
    info: DecodedInfo,
    scratch: Vec<f32>,
    decoded_frames: u64,
    /// When seeking accurately, skip leading frames until reaching target timestamp.
    skip_until_frame: Option<u64>,
}

impl SymphoniaTrackDecoder {
    pub fn open(source: Box<dyn MediaSource>) -> AudioResult<Self> {
        let mut hint = Hint::new();
        let src_hint = source.hint();
        if let Some(ext) = src_hint.extension.as_deref() {
            hint.with_extension(ext);
        }
        if let Some(mime) = src_hint.mime.as_deref() {
            hint.mime_type(mime);
        }

        let adapter = MediaSourceAdapter { inner: source };
        let mss = MediaSourceStream::new(Box::new(adapter), Default::default());
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| AudioError::Unsupported(format!("container probe failed: {e}")))?;

        let track = format
            .tracks()
            .iter()
            .find(|t| matches!(t.codec_params, Some(CodecParameters::Audio(_))))
            .ok_or_else(|| AudioError::Unsupported("no audio track in container".to_string()))?;

        let track_id = track.id;
        let audio_params = match track.codec_params.as_ref() {
            Some(CodecParameters::Audio(p)) => p.clone(),
            _ => {
                return Err(AudioError::Unsupported(
                    "missing audio codec params".to_string(),
                ));
            }
        };

        let is_opus = audio_params.codec == CODEC_ID_OPUS;
        let sample_rate = if is_opus {
            48_000
        } else {
            audio_params.sample_rate.unwrap_or(44_100)
        };
        let channels = audio_params
            .channels
            .as_ref()
            .map(|c| c.count() as u16)
            .unwrap_or(2)
            .max(1);
        let time_base = track
            .time_base
            .unwrap_or_else(|| TimeBase::try_from_recip(sample_rate).unwrap_or_default());

        let total_frames = track.num_frames;
        let duration_ms = total_frames.and_then(|n| {
            let t = time_base.calc_duration(n.into())?;
            Some(t.as_millis().max(0) as u64)
        });

        let decoder = if is_opus {
            let opus =
                OpusPacketDecoder::new(channels as usize, audio_params.extra_data.as_deref())?;
            ActiveDecoder::Opus(opus)
        } else {
            let opts = AudioDecoderOptions::default();
            let dec = symphonia::default::get_codecs()
                .make_audio_decoder(&audio_params, &opts)
                .map_err(|e| AudioError::Unsupported(format!("codec init failed: {e}")))?;
            ActiveDecoder::Symphonia(dec)
        };

        Ok(Self {
            format,
            track_id,
            time_base,
            decoder,
            info: DecodedInfo {
                sample_rate,
                channels,
                duration_ms,
                total_frames,
            },
            scratch: Vec::with_capacity(8192),
            decoded_frames: 0,
            skip_until_frame: None,
        })
    }
}

impl TrackDecoder for SymphoniaTrackDecoder {
    fn info(&self) -> DecodedInfo {
        self.info
    }

    fn next_packet(&mut self, out: &mut Vec<f32>) -> AudioResult<usize> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(0),
                Err(SymphoniaError::IoError(ref ioe))
                    if ioe.kind() == io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(0);
                }
                Err(SymphoniaError::ResetRequired) => {
                    match &mut self.decoder {
                        ActiveDecoder::Symphonia(d) => d.reset(),
                        ActiveDecoder::Opus(d) => d.reset(),
                    }
                    continue;
                }
                Err(e) => return Err(AudioError::Decode(e.to_string())),
            };

            if packet.track_id != self.track_id {
                continue;
            }

            let out_start = out.len();
            let frames = match &mut self.decoder {
                ActiveDecoder::Opus(opus) => opus.decode_packet(&packet.data, out)?,
                ActiveDecoder::Symphonia(dec) => match dec.decode(&packet) {
                    Ok(buf_ref) => {
                        let frames = buf_ref.frames();
                        let ch = buf_ref.spec().channels().count();
                        if frames == 0 || ch == 0 {
                            0
                        } else {
                            let total_samples = frames * ch;
                            if self.scratch.len() < total_samples {
                                self.scratch.resize(total_samples, 0.0);
                            }
                            buf_ref.copy_to_slice_interleaved(&mut self.scratch[..total_samples]);
                            append_as_stereo(&self.scratch[..total_samples], ch, out);
                            frames
                        }
                    }
                    Err(SymphoniaError::DecodeError(msg)) => {
                        tracing::debug!(error = msg, "skipping corrupt packet");
                        continue;
                    }
                    Err(e) => return Err(AudioError::Decode(e.to_string())),
                },
            };

            if frames == 0 {
                continue;
            }

            // Apply post-seek accurate frame trimming if needed.
            if let Some(target_frame) = self.skip_until_frame {
                let end_frame = self.decoded_frames + frames as u64;
                if end_frame <= target_frame {
                    out.truncate(out_start);
                    self.decoded_frames = end_frame;
                    continue;
                }
                let trim_frames = target_frame.saturating_sub(self.decoded_frames) as usize;
                self.skip_until_frame = None;
                if trim_frames > 0 {
                    let trim_samples = trim_frames * 2;
                    let produced = out.len() - out_start;
                    if trim_samples < produced {
                        out.drain(out_start..out_start + trim_samples);
                    } else {
                        out.truncate(out_start);
                    }
                }
                self.decoded_frames = end_frame;
                let kept = (out.len() - out_start) / 2;
                if kept == 0 {
                    continue;
                }
                return Ok(kept);
            }

            self.decoded_frames += frames as u64;
            return Ok(frames);
        }
    }

    fn seek_ms(&mut self, ms: u64) -> AudioResult<u64> {
        let seek_to = SeekTo::Time {
            time: Time::from_millis_u64(ms),
            track_id: Some(self.track_id),
        };
        let seeked = self
            .format
            .seek(SeekMode::Accurate, seek_to)
            .map_err(|e| AudioError::Seek(e.to_string()))?;

        match &mut self.decoder {
            ActiveDecoder::Symphonia(d) => d.reset(),
            ActiveDecoder::Opus(d) => d.reset(),
        }

        let target_frames = (ms * u64::from(self.info.sample_rate)) / 1000;
        let actual_time = self.time_base.calc_time_saturating(seeked.actual_ts);
        let actual_ms = actual_time.as_millis().max(0) as u64;
        let actual_frames = (actual_ms * u64::from(self.info.sample_rate)) / 1000;

        self.decoded_frames = actual_frames;
        if target_frames > actual_frames {
            self.skip_until_frame = Some(target_frames);
            Ok(ms)
        } else {
            self.skip_until_frame = None;
            Ok(actual_ms)
        }
    }

    fn position_ms(&self) -> u64 {
        let sr = u64::from(self.info.sample_rate.max(1));
        (self.decoded_frames * 1000) / sr
    }
}

fn append_as_stereo(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    match channels {
        2 => out.extend_from_slice(interleaved),
        1 => {
            out.reserve(interleaved.len() * 2);
            for &s in interleaved {
                out.push(s);
                out.push(s);
            }
        }
        ch => {
            let frames = interleaved.len() / ch;
            out.reserve(frames * 2);
            for frame in interleaved.chunks_exact(ch) {
                out.push(frame[0]);
                out.push(frame[1]);
            }
        }
    }
}
