import 'package:material_ui/material_ui.dart';

import '../../core/aether_state.dart';
import '../../core/formatting.dart';
import '../../core/theme/tokens.dart';
import '../../src/rust/api/core_api.dart';
import 'eq_editor.dart';
import 'level_meter.dart';
import 'loop_waveform.dart';

/// Dockable Sound Lab panel inspired by [untitled]:
/// enables responsive low-latency mode (<= 80 ms + 20 Hz meters) while open.
class SoundLabPanel extends StatefulWidget {
  final AetherAppState state;
  final VoidCallback onClose;

  const SoundLabPanel({
    super.key,
    required this.state,
    required this.onClose,
  });

  @override
  State<SoundLabPanel> createState() => _SoundLabPanelState();
}

class _SoundLabPanelState extends State<SoundLabPanel> {
  bool _globalScope = false;

  @override
  void initState() {
    super.initState();
    if (widget.state.isReady) {
      setSoundResponsive(on_: true);
    }
  }

  @override
  void dispose() {
    if (widget.state.isReady) {
      setSoundResponsive(on_: false);
    }
    super.dispose();
  }

  void _updateFx(FfiFxParams fx) {
    widget.state.pushSoundFxThrottled(fx, globalScope: _globalScope);
  }

  Future<void> _savePresetDialog(FfiFxParams currentFx) async {
    final ctrl = TextEditingController();
    final name = await showDialog<String>(
      context: context,
      builder: (ctx) => AlertDialog(
        backgroundColor: AetherColors.surface,
        title: const Text('Сохранить пресет'),
        content: TextField(
          controller: ctrl,
          autofocus: true,
          decoration: const InputDecoration(hintText: 'Название пресета'),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(),
            child: const Text('Отмена'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(ctrl.text.trim()),
            child: const Text('Сохранить'),
          ),
        ],
      ),
    );
    if (name != null && name.isNotEmpty) {
      await saveSoundPreset(name: name, fx: currentFx);
      await widget.state.refreshPresets();
    }
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.state,
      builder: (context, _) {
        final snd = widget.state.sound;
        final eff = snd.effective;
        final fx = eff.fx;

        return Container(
          width: 390,
          decoration: const BoxDecoration(
            color: AetherColors.sidebar,
            border: Border(left: BorderSide(color: AetherColors.border)),
          ),
          child: Column(
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 12, 8, 10),
                child: Row(
                  children: [
                    const Icon(Icons.tune_rounded, size: 18, color: AetherColors.accent),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        'Звуковая лаборатория',
                        style: Theme.of(context).textTheme.titleMedium,
                      ),
                    ),
                    TextButton(
                      onPressed: () => resetSound(globalScope: _globalScope),
                      child: const Text('Сброс', style: TextStyle(fontSize: 12)),
                    ),
                    IconButton(
                      onPressed: widget.onClose,
                      icon: const Icon(Icons.close_rounded, size: 18),
                    ),
                  ],
                ),
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(14, 0, 14, 10),
                child: SegmentedButton<bool>(
                  segments: const [
                    ButtonSegment(value: false, label: Text('Текущий трек')),
                    ButtonSegment(value: true, label: Text('Глобально')),
                  ],
                  selected: {_globalScope},
                  onSelectionChanged: (s) =>
                      setState(() => _globalScope = s.first),
                ),
              ),
              const Divider(height: 1),
              Expanded(
                child: ListView(
                  padding: const EdgeInsets.all(14),
                  children: [
                    // Live stereo peak & GR meter
                    LevelMeterBar(
                      peakLDb: widget.state.peakLDb,
                      peakRDb: widget.state.peakRDb,
                      gainReductionDb: widget.state.gainReductionDb,
                    ),
                    const SizedBox(height: 12),

                    // Presets strip
                    _card(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Row(
                            children: [
                              const Text(
                                'Пресеты',
                                style: TextStyle(
                                  fontSize: 13,
                                  fontWeight: FontWeight.w600,
                                ),
                              ),
                              const Spacer(),
                              TextButton.icon(
                                onPressed: () => _savePresetDialog(fx),
                                icon: const Icon(Icons.add_rounded, size: 16),
                                label: const Text(
                                  'Сохранить',
                                  style: TextStyle(fontSize: 12),
                                ),
                              ),
                            ],
                          ),
                          const SizedBox(height: 6),
                          Wrap(
                            spacing: 6,
                            runSpacing: 6,
                            children: [
                              for (final p in widget.state.presets)
                                InputChip(
                                  label: Text(
                                    p.name,
                                    style: const TextStyle(fontSize: 11.5),
                                  ),
                                  selected: snd.fxPresetId == p.id,
                                  onPressed: () => applySoundPreset(
                                    id: p.id,
                                    globalScope: _globalScope,
                                  ),
                                  onDeleted: p.builtin
                                      ? null
                                      : () async {
                                          await deleteSoundPreset(id: p.id);
                                          await widget.state.refreshPresets();
                                        },
                                ),
                            ],
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(height: 12),

                    // Speed / Pitch / Varispeed / Gain
                    _card(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Row(
                            children: [
                              const Icon(
                                Icons.speed_rounded,
                                size: 16,
                                color: AetherColors.accent,
                              ),
                              const SizedBox(width: 6),
                              const Expanded(
                                child: Text(
                                  'Скорость, Тон и Гейн',
                                  style: TextStyle(
                                    fontSize: 13,
                                    fontWeight: FontWeight.w600,
                                  ),
                                ),
                              ),
                              FilterChip(
                                label: const Text(
                                  'Varispeed',
                                  style: TextStyle(fontSize: 11),
                                ),
                                selected: eff.varispeed,
                                onSelected: (v) => setSoundSpeedMode(
                                  varispeed: v,
                                  globalScope: _globalScope,
                                ),
                              ),
                            ],
                          ),
                          const SizedBox(height: 8),
                          _labeledSlider(
                            label: 'Скорость',
                            readout: '${eff.speed.toStringAsFixed(2)}×',
                            value: eff.speed.clamp(0.5, 2.0),
                            min: 0.5,
                            max: 2.0,
                            onChanged: (v) => setSoundSpeed(
                              speed: v,
                              globalScope: _globalScope,
                            ),
                          ),
                          _labeledSlider(
                            label: 'Тон',
                            readout: formatPitchCents(eff.pitchCents),
                            value: eff.pitchCents.toDouble().clamp(-1200, 1200),
                            min: -1200,
                            max: 1200,
                            enabled: !eff.varispeed,
                            onChanged: (v) => setSoundPitch(
                              cents: v.round(),
                              globalScope: _globalScope,
                            ),
                          ),
                          _labeledSlider(
                            label: 'Гейн',
                            readout: formatDb(eff.gainDb),
                            value: eff.gainDb.clamp(-24.0, 12.0),
                            min: -24.0,
                            max: 12.0,
                            onChanged: (v) => setSoundGain(
                              db: v,
                              globalScope: _globalScope,
                            ),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(height: 12),

                    // A-B Loop + Waveform
                    LoopWaveformCard(state: widget.state),
                    const SizedBox(height: 12),

                    // 10-band Parametric EQ
                    EqEditorCard(
                      eq: fx.eq,
                      onChanged: (nextEq) => _updateFx(
                        FfiFxParams(
                          version: fx.version,
                          eq: nextEq,
                          compressor: fx.compressor,
                          delay: fx.delay,
                          reverb: fx.reverb,
                          stereo: fx.stereo,
                          limiter: fx.limiter,
                        ),
                      ),
                    ),
                    const SizedBox(height: 12),

                    // Reverb
                    _reverbCard(fx),
                    const SizedBox(height: 12),

                    // Delay
                    _delayCard(fx),
                    const SizedBox(height: 12),

                    // Compressor
                    _compressorCard(fx),
                    const SizedBox(height: 12),

                    // Stereo & Limiter
                    _stereoAndLimiterCard(fx),
                    const SizedBox(height: 16),
                  ],
                ),
              ),
            ],
          ),
        );
      },
    );
  }

  Widget _reverbCard(FfiFxParams fx) {
    final rev = fx.reverb;
    return _card(
      child: Column(
        children: [
          Row(
            children: [
              const Icon(Icons.blur_on_rounded, size: 16, color: AetherColors.accent),
              const SizedBox(width: 6),
              const Expanded(
                child: Text(
                  'Реверб',
                  style: TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
                ),
              ),
              Switch(
                value: rev != null,
                onChanged: (on) => _updateFx(
                  FfiFxParams(
                    version: fx.version,
                    eq: fx.eq,
                    compressor: fx.compressor,
                    delay: fx.delay,
                    reverb: on
                        ? const FfiReverbParams(
                            roomSize: 0.72,
                            decay: 0.65,
                            predelayMs: 20.0,
                            damping: 0.45,
                            width: 1.0,
                            mix: 0.28,
                          )
                        : null,
                    stereo: fx.stereo,
                    limiter: fx.limiter,
                  ),
                ),
              ),
            ],
          ),
          if (rev != null) ...[
            _labeledSlider(
              label: 'Микс',
              readout: '${(rev.mix * 100).round()}%',
              value: rev.mix.clamp(0.0, 1.0),
              min: 0.0,
              max: 1.0,
              onChanged: (v) => _setReverb(fx, rev, mix: v),
            ),
            _labeledSlider(
              label: 'Комната',
              readout: '${(rev.roomSize * 100).round()}%',
              value: rev.roomSize.clamp(0.0, 1.0),
              min: 0.0,
              max: 1.0,
              onChanged: (v) => _setReverb(fx, rev, roomSize: v),
            ),
            _labeledSlider(
              label: 'Затухание',
              readout: '${(rev.decay * 100).round()}%',
              value: rev.decay.clamp(0.0, 1.0),
              min: 0.0,
              max: 1.0,
              onChanged: (v) => _setReverb(fx, rev, decay: v),
            ),
            _labeledSlider(
              label: 'Демпфир.',
              readout: '${(rev.damping * 100).round()}%',
              value: rev.damping.clamp(0.0, 1.0),
              min: 0.0,
              max: 1.0,
              onChanged: (v) => _setReverb(fx, rev, damping: v),
            ),
          ],
        ],
      ),
    );
  }

  void _setReverb(
    FfiFxParams fx,
    FfiReverbParams r, {
    double? roomSize,
    double? decay,
    double? damping,
    double? mix,
  }) {
    _updateFx(
      FfiFxParams(
        version: fx.version,
        eq: fx.eq,
        compressor: fx.compressor,
        delay: fx.delay,
        reverb: FfiReverbParams(
          roomSize: roomSize ?? r.roomSize,
          decay: decay ?? r.decay,
          predelayMs: r.predelayMs,
          damping: damping ?? r.damping,
          width: r.width,
          mix: mix ?? r.mix,
        ),
        stereo: fx.stereo,
        limiter: fx.limiter,
      ),
    );
  }

  Widget _delayCard(FfiFxParams fx) {
    final d = fx.delay;
    return _card(
      child: Column(
        children: [
          Row(
            children: [
              const Icon(Icons.graphic_eq_rounded, size: 16, color: AetherColors.accent),
              const SizedBox(width: 6),
              const Expanded(
                child: Text(
                  'Дилей',
                  style: TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
                ),
              ),
              Switch(
                value: d != null,
                onChanged: (on) => _updateFx(
                  FfiFxParams(
                    version: fx.version,
                    eq: fx.eq,
                    compressor: fx.compressor,
                    delay: on
                        ? const FfiDelayParams(
                            timeMs: 320.0,
                            feedback: 0.35,
                            dampingHz: 5500.0,
                            mix: 0.2,
                          )
                        : null,
                    reverb: fx.reverb,
                    stereo: fx.stereo,
                    limiter: fx.limiter,
                  ),
                ),
              ),
            ],
          ),
          if (d != null) ...[
            _labeledSlider(
              label: 'Время',
              readout: '${d.timeMs.round()} ms',
              value: d.timeMs.clamp(10.0, 2000.0),
              min: 10.0,
              max: 2000.0,
              onChanged: (v) => _setDelay(fx, d, timeMs: v),
            ),
            _labeledSlider(
              label: 'Feedback',
              readout: '${(d.feedback * 100).round()}%',
              value: d.feedback.clamp(0.0, 0.9),
              min: 0.0,
              max: 0.9,
              onChanged: (v) => _setDelay(fx, d, feedback: v),
            ),
            _labeledSlider(
              label: 'Микс',
              readout: '${(d.mix * 100).round()}%',
              value: d.mix.clamp(0.0, 1.0),
              min: 0.0,
              max: 1.0,
              onChanged: (v) => _setDelay(fx, d, mix: v),
            ),
          ],
        ],
      ),
    );
  }

  void _setDelay(
    FfiFxParams fx,
    FfiDelayParams d, {
    double? timeMs,
    double? feedback,
    double? mix,
  }) {
    _updateFx(
      FfiFxParams(
        version: fx.version,
        eq: fx.eq,
        compressor: fx.compressor,
        delay: FfiDelayParams(
          timeMs: timeMs ?? d.timeMs,
          feedback: feedback ?? d.feedback,
          dampingHz: d.dampingHz,
          mix: mix ?? d.mix,
        ),
        reverb: fx.reverb,
        stereo: fx.stereo,
        limiter: fx.limiter,
      ),
    );
  }

  Widget _compressorCard(FfiFxParams fx) {
    final c = fx.compressor;
    return _card(
      child: Column(
        children: [
          Row(
            children: [
              const Icon(Icons.compress_rounded, size: 16, color: AetherColors.accent),
              const SizedBox(width: 6),
              const Expanded(
                child: Text(
                  'Компрессор',
                  style: TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
                ),
              ),
              Switch(
                value: c != null,
                onChanged: (on) => _updateFx(
                  FfiFxParams(
                    version: fx.version,
                    eq: fx.eq,
                    compressor: on
                        ? const FfiCompressorParams(
                            thresholdDb: -16.0,
                            ratio: 3.0,
                            attackMs: 10.0,
                            releaseMs: 120.0,
                            makeupDb: 1.5,
                            mix: 0.8,
                          )
                        : null,
                    delay: fx.delay,
                    reverb: fx.reverb,
                    stereo: fx.stereo,
                    limiter: fx.limiter,
                  ),
                ),
              ),
            ],
          ),
          if (c != null) ...[
            _labeledSlider(
              label: 'Порог',
              readout: formatDb(c.thresholdDb),
              value: c.thresholdDb.clamp(-40.0, 0.0),
              min: -40.0,
              max: 0.0,
              onChanged: (v) => _setComp(fx, c, thresholdDb: v),
            ),
            _labeledSlider(
              label: 'Ratio',
              readout: '${c.ratio.toStringAsFixed(1)}:1',
              value: c.ratio.clamp(1.0, 20.0),
              min: 1.0,
              max: 20.0,
              onChanged: (v) => _setComp(fx, c, ratio: v),
            ),
            _labeledSlider(
              label: 'Makeup',
              readout: formatDb(c.makeupDb),
              value: c.makeupDb.clamp(0.0, 12.0),
              min: 0.0,
              max: 12.0,
              onChanged: (v) => _setComp(fx, c, makeupDb: v),
            ),
          ],
        ],
      ),
    );
  }

  void _setComp(
    FfiFxParams fx,
    FfiCompressorParams c, {
    double? thresholdDb,
    double? ratio,
    double? makeupDb,
  }) {
    _updateFx(
      FfiFxParams(
        version: fx.version,
        eq: fx.eq,
        compressor: FfiCompressorParams(
          thresholdDb: thresholdDb ?? c.thresholdDb,
          ratio: ratio ?? c.ratio,
          attackMs: c.attackMs,
          releaseMs: c.releaseMs,
          makeupDb: makeupDb ?? c.makeupDb,
          mix: c.mix,
        ),
        delay: fx.delay,
        reverb: fx.reverb,
        stereo: fx.stereo,
        limiter: fx.limiter,
      ),
    );
  }

  Widget _stereoAndLimiterCard(FfiFxParams fx) {
    final st = fx.stereo;
    return _card(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Row(
            children: [
              Icon(Icons.surround_sound_rounded, size: 16, color: AetherColors.accent),
              SizedBox(width: 6),
              Text(
                'Стерео и Лимитер (−1 dBTP)',
                style: TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
              ),
            ],
          ),
          const SizedBox(height: 8),
          _labeledSlider(
            label: 'Ширина',
            readout: '${(st.width * 100).round()}%',
            value: st.width.clamp(0.0, 2.0),
            min: 0.0,
            max: 2.0,
            onChanged: (v) => _updateFx(
              FfiFxParams(
                version: fx.version,
                eq: fx.eq,
                compressor: fx.compressor,
                delay: fx.delay,
                reverb: fx.reverb,
                stereo: FfiStereoParams(
                  balance: st.balance,
                  width: v,
                  mono: st.mono,
                  swapLr: st.swapLr,
                ),
                limiter: fx.limiter,
              ),
            ),
          ),
          _labeledSlider(
            label: 'Баланс',
            readout: '${(st.balance * 100).round()}',
            value: st.balance.clamp(-1.0, 1.0),
            min: -1.0,
            max: 1.0,
            onChanged: (v) => _updateFx(
              FfiFxParams(
                version: fx.version,
                eq: fx.eq,
                compressor: fx.compressor,
                delay: fx.delay,
                reverb: fx.reverb,
                stereo: FfiStereoParams(
                  balance: v,
                  width: st.width,
                  mono: st.mono,
                  swapLr: st.swapLr,
                ),
                limiter: fx.limiter,
              ),
            ),
          ),
          Wrap(
            spacing: 8,
            children: [
              FilterChip(
                label: const Text('Моно', style: TextStyle(fontSize: 11.5)),
                selected: st.mono,
                onSelected: (v) => _updateFx(
                  FfiFxParams(
                    version: fx.version,
                    eq: fx.eq,
                    compressor: fx.compressor,
                    delay: fx.delay,
                    reverb: fx.reverb,
                    stereo: FfiStereoParams(
                      balance: st.balance,
                      width: st.width,
                      mono: v,
                      swapLr: st.swapLr,
                    ),
                    limiter: fx.limiter,
                  ),
                ),
              ),
              FilterChip(
                label: const Text('Swap L/R', style: TextStyle(fontSize: 11.5)),
                selected: st.swapLr,
                onSelected: (v) => _updateFx(
                  FfiFxParams(
                    version: fx.version,
                    eq: fx.eq,
                    compressor: fx.compressor,
                    delay: fx.delay,
                    reverb: fx.reverb,
                    stereo: FfiStereoParams(
                      balance: st.balance,
                      width: st.width,
                      mono: st.mono,
                      swapLr: v,
                    ),
                    limiter: fx.limiter,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
          SegmentedButton<int>(
            segments: const [
              ButtonSegment(value: 0, label: Text('Авто')),
              ButtonSegment(value: 1, label: Text('Вкл')),
              ButtonSegment(value: 2, label: Text('Выкл')),
            ],
            selected: {fx.limiter},
            onSelectionChanged: (s) => _updateFx(
              FfiFxParams(
                version: fx.version,
                eq: fx.eq,
                compressor: fx.compressor,
                delay: fx.delay,
                reverb: fx.reverb,
                stereo: fx.stereo,
                limiter: s.first,
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _card({required Widget child}) {
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: AetherColors.surface,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: AetherColors.border, width: 0.8),
      ),
      child: child,
    );
  }

  Widget _labeledSlider({
    required String label,
    required String readout,
    required double value,
    required double min,
    required double max,
    required ValueChanged<double> onChanged,
    bool enabled = true,
  }) {
    return Row(
      children: [
        SizedBox(
          width: 66,
          child: Text(
            label,
            style: TextStyle(
              fontSize: 11.5,
              color: enabled
                  ? AetherColors.textSecondary
                  : AetherColors.textMuted,
            ),
          ),
        ),
        Expanded(
          child: Slider(
            value: value,
            min: min,
            max: max,
            onChanged: enabled ? onChanged : null,
          ),
        ),
        SizedBox(
          width: 78,
          child: Text(
            readout,
            textAlign: TextAlign.right,
            style: TextStyle(
              fontSize: 11,
              color: enabled
                  ? AetherColors.textPrimary
                  : AetherColors.textMuted,
            ),
          ),
        ),
      ],
    );
  }
}
