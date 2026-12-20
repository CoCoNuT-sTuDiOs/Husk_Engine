import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:husk_app/src/rust/api/simple.dart' as rust;
import 'package:husk_app/studio/state/studio_controller.dart';
import 'package:husk_app/ui/husk_theme.dart';
import 'package:husk_app/ui/messages.dart';
import 'package:husk_app/ui/widgets/number_field.dart';

/// Properties > Material > Generate texture...: pick a pattern, set it, see it
/// tiled, and put it on the active object with its normal, roughness and occlusion
/// maps.
Future<void> showGenerateTextureDialog(
  BuildContext context,
  StudioController studio,
) {
  return showDialog<void>(
    context: context,
    builder: (_) =>
        _GenerateTextureDialog(studio: studio, messageContext: context),
  );
}

class _GenerateTextureDialog extends StatefulWidget {
  const _GenerateTextureDialog({
    required this.studio,
    required this.messageContext,
  });

  final StudioController studio;
  final BuildContext messageContext;

  @override
  State<_GenerateTextureDialog> createState() => _GenerateTextureDialogState();
}

class _GenerateTextureDialogState extends State<_GenerateTextureDialog> {
  // Which settings each pattern uses.
  static const Map<String, Set<String>> _uses = {
    'checker': {},
    'brick': {'mortar', 'smooth', 'bias'},
    'tiles': {'mortar', 'smooth', 'bias'},
    'noise': {'detail', 'roughness', 'seed'},
    'marble': {'distortion', 'detail', 'roughness', 'seed'},
    'wood': {'distortion', 'detail', 'roughness', 'seed'},
    'stripes': {'distortion', 'detail', 'roughness', 'seed'},
    'weave': {},
    'rock': {'detail', 'roughness', 'seed'},
    'terrain': {'detail', 'roughness', 'seed'},
    'brushed': {'detail', 'roughness', 'seed'},
    'camouflage': {'detail', 'roughness', 'seed'},
    'cells': {'roughness', 'seed'},
    'stone': {'mortar', 'smooth', 'roughness', 'seed'},
    'mosaic': {'mortar', 'smooth', 'roughness', 'seed'},
    'cracks': {'mortar', 'roughness', 'seed'},
    'dots': {'mortar', 'smooth', 'roughness', 'seed'},
    'magic': {'distortion', 'detail'},
    'gradient': {},
    'hex': {'mortar', 'smooth', 'bias'},
    'herringbone': {'mortar', 'smooth', 'bias'},
    'chevron': {'mortar', 'smooth', 'bias'},
  };

  static const Map<String, String> _countLabels = {
    'checker': 'Squares',
    'brick': 'Bricks across',
    'tiles': 'Tiles across',
    'noise': 'Cells',
    'marble': 'Bands',
    'wood': 'Rings',
    'stripes': 'Stripes',
    'weave': 'Threads',
    'rock': 'Cells',
    'terrain': 'Cells',
    'brushed': 'Fineness',
    'camouflage': 'Blobs',
    'cells': 'Cells',
    'stone': 'Stones across',
    'mosaic': 'Tiles across',
    'cracks': 'Cells',
    'dots': 'Dots across',
    'magic': 'Repeats',
    'gradient': 'Spots across',
    'hex': 'Hexes across',
    'herringbone': 'Blocks across',
    'chevron': 'V shapes',
  };

  static const Map<String, (int, int)> _countRanges = {
    'checker': (2, 32),
    'brick': (2, 16),
    'tiles': (2, 16),
    'noise': (1, 16),
    'marble': (1, 12),
    'wood': (2, 24),
    'stripes': (1, 24),
    'weave': (2, 16),
    'rock': (1, 12),
    'terrain': (1, 12),
    'brushed': (1, 8),
    'camouflage': (1, 12),
    'cells': (2, 24),
    'stone': (2, 16),
    'mosaic': (2, 32),
    'cracks': (2, 16),
    'dots': (2, 32),
    'magic': (1, 4),
    'gradient': (1, 16),
    'hex': (2, 24),
    'herringbone': (1, 16),
    'chevron': (1, 12),
  };

  static const Map<String, List<String>> _colourLabels = {
    'checker': ['Square 1', 'Square 2'],
    'brick': ['Brick', 'Brick 2', 'Mortar'],
    'tiles': ['Tile', 'Tile 2', 'Grout'],
    'noise': ['Dark', 'Light'],
    'marble': ['Stone', 'Veins'],
    'wood': ['Light wood', 'Dark wood'],
    'stripes': ['Valley', 'Ridge'],
    'weave': ['Thread across', 'Thread down'],
    'rock': ['Dark rock', 'Light rock'],
    'terrain': ['Low', 'High'],
    'brushed': ['Dark', 'Light'],
    'camouflage': ['Colour 1', 'Colour 2', 'Colour 3'],
    'cells': ['Colour 1', 'Colour 2'],
    'stone': ['Stone', 'Stone 2', 'Grout'],
    'mosaic': ['Tile', 'Tile 2', 'Grout'],
    'cracks': ['Ground', 'Cracks', 'Ground 2'],
    'dots': ['Dots', 'Background'],
    'magic': [],
    'gradient': ['Centre', 'Edge'],
    'hex': ['Tile', 'Tile 2', 'Grout'],
    'herringbone': ['Wood', 'Wood 2', 'Gap'],
    'chevron': ['Wood', 'Wood 2', 'Gap'],
  };

  static const List<int> _sizes = [512, 1024, 2048];

  late final List<String> _names;
  late rust.TextureRecipe _recipe;
  ui.Image? _preview;
  Timer? _debounce;
  bool _working = false;

  @override
  void initState() {
    super.initState();
    _names = rust.texturePatternNames();
    _recipe = rust.textureDefaultRecipe(pattern: _names.first);
    _refreshPreview();
  }

  @override
  void dispose() {
    _debounce?.cancel();
    _preview?.dispose();
    super.dispose();
  }

// The Voronoi patterns use the Roughness slider for how scattered their points are.
  static const Set<String> _voronoi = {
    'cells',
    'stone',
    'mosaic',
    'cracks',
    'dots',
  };

  String _mortarLabel(String pattern) => pattern == 'cracks'
      ? 'Crack width'
      : pattern == 'dots'
      ? 'Dot size'
      : 'Joint width';

  String _roughLabel(String pattern) =>
      _voronoi.contains(pattern) ? 'Randomness' : 'Roughness';

  rust.TextureRecipe _copy(
    rust.TextureRecipe r, {
    int? size,
    int? count,
    double? mortar,
    double? smooth,
    double? bias,
    double? distortion,
    double? detail,
    double? roughness,
    int? seed,
    (double, double, double)? colourA,
    (double, double, double)? colourB,
    (double, double, double)? colourC,
    double? bump,
    double? shine,
  }) {
    return rust.TextureRecipe(
      pattern: r.pattern,
      size: size ?? r.size,
      count: count ?? r.count,
      mortar: mortar ?? r.mortar,
      smooth: smooth ?? r.smooth,
      bias: bias ?? r.bias,
      distortion: distortion ?? r.distortion,
      detail: detail ?? r.detail,
      roughness: roughness ?? r.roughness,
      seed: seed ?? r.seed,
      colourA: colourA ?? r.colourA,
      colourB: colourB ?? r.colourB,
      colourC: colourC ?? r.colourC,
      bump: bump ?? r.bump,
      shine: shine ?? r.shine,
    );
  }

  void _change(rust.TextureRecipe next) {
    setState(() => _recipe = next);
    _debounce?.cancel();
    _debounce = Timer(const Duration(milliseconds: 150), _refreshPreview);
  }

  void _pick(String name) {
    final fresh = rust.textureDefaultRecipe(pattern: name);
    _change(_copy(fresh, size: _recipe.size));
  }

  void _refreshPreview() {
    final bytes = rust.texturePreview(recipe: _recipe);
    if (bytes.length != 128 * 128 * 4) return;
    ui.decodeImageFromPixels(bytes, 128, 128, ui.PixelFormat.rgba8888, (image) {
      if (!mounted) {
        image.dispose();
        return;
      }
      setState(() {
        _preview?.dispose();
        _preview = image;
      });
    });
  }

  Future<void> _apply() async {
    setState(() => _working = true);
    // Lets the button show "Working..." before the engine is busy.
    await Future<void>.delayed(const Duration(milliseconds: 60));
    final (applied, message) = widget.studio.generateTexture(_recipe);
    if (!mounted) return;
    final outer = widget.messageContext;
    if (applied) {
      Navigator.of(context).pop();
    } else {
      setState(() => _working = false);
    }
    if (outer.mounted) showMessage(outer, message);
  }

  Widget _slider(
    String label,
    double value,
    double min,
    double max,
    ValueChanged<double> onChanged, {
    int digits = 2,
    int? divisions,
  }) {
    return Row(
      children: [
        SizedBox(width: 100, child: Text(label, style: HuskText.readout)),
        Expanded(
          child: Slider(
            value: value.clamp(min, max).toDouble(),
            min: min,
            max: max,
            divisions: divisions,
            onChanged: onChanged,
          ),
        ),
        SizedBox(
          width: 44,
          child: Text(
            value.toStringAsFixed(digits),
            textAlign: TextAlign.right,
            style: HuskText.readout,
          ),
        ),
      ],
    );
  }

  Widget _colour(
    String label,
    (double, double, double) value,
    ValueChanged<(double, double, double)> onChanged,
  ) {
    final (r, g, b) = value;
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Container(
                width: 18,
                height: 18,
                decoration: BoxDecoration(
                  color: Color.from(alpha: 1, red: r, green: g, blue: b),
                  border: Border.all(color: HuskColors.border),
                  borderRadius: BorderRadius.circular(3),
                ),
              ),
              const SizedBox(width: 8),
              Text(label, style: HuskText.readout),
            ],
          ),
          const SizedBox(height: 4),
          Row(
            children: [
              Expanded(
                child: NumberField(
                  label: 'R',
                  labelColor: HuskColors.error,
                  value: (r * 255).roundToDouble(),
                  onChanged: (v) =>
                      onChanged((v.clamp(0.0, 255.0) / 255, g, b)),
                ),
              ),
              const SizedBox(width: 6),
              Expanded(
                child: NumberField(
                  label: 'G',
                  labelColor: HuskColors.success,
                  value: (g * 255).roundToDouble(),
                  onChanged: (v) =>
                      onChanged((r, v.clamp(0.0, 255.0) / 255, b)),
                ),
              ),
              const SizedBox(width: 6),
              Expanded(
                child: NumberField(
                  label: 'B',
                  labelColor: HuskColors.blue,
                  value: (b * 255).roundToDouble(),
                  onChanged: (v) =>
                      onChanged((r, g, v.clamp(0.0, 255.0) / 255)),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final r = _recipe;
    final uses = _uses[r.pattern] ?? const <String>{};
    final (low, high) = _countRanges[r.pattern] ?? (2, 16);
    final colourLabels = _colourLabels[r.pattern] ?? const ['Colour 1', 'Colour 2'];
    final colours = [r.colourA, r.colourB, r.colourC];
    final setColour = [
      (( double, double, double) v) => _change(_copy(r, colourA: v)),
      ((double, double, double) v) => _change(_copy(r, colourB: v)),
      ((double, double, double) v) => _change(_copy(r, colourC: v)),
    ];

    return Dialog(
      backgroundColor: HuskColors.panel,
      insetPadding: const EdgeInsets.all(24),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 640, maxHeight: 780),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 16, 8, 8),
              child: Row(
                children: [
                  const Expanded(
                    child: Text(
                      'Generate texture',
                      style: TextStyle(fontSize: 20, fontWeight: FontWeight.w700),
                    ),
                  ),
                  IconButton(
                    tooltip: 'Close',
                    onPressed: () => Navigator.of(context).pop(),
                    icon: const Icon(Icons.close),
                  ),
                ],
              ),
            ),
            const Divider(height: 1, color: HuskColors.border),
            Flexible(
              child: SingleChildScrollView(
                padding: const EdgeInsets.fromLTRB(24, 16, 24, 8),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      children: [
                        for (final name in _names)
                          ChoiceChip(
                            label: Text(name),
                            selected: name == r.pattern,
                            onSelected: (_) => _pick(name),
                          ),
                      ],
                    ),
                    const SizedBox(height: 16),
                    Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Container(
                              width: 176,
                              height: 176,
                              clipBehavior: Clip.antiAlias,
                              decoration: BoxDecoration(
                                border: Border.all(color: HuskColors.border),
                              ),
                              child: _preview == null
                                  ? const Center(
                                      child: CircularProgressIndicator(
                                        color: HuskColors.orange,
                                      ),
                                    )
                                  : RawImage(
                                      image: _preview,
                                      scale: 128 / 88,
                                      repeat: ImageRepeat.repeat,
                                      filterQuality: FilterQuality.medium,
                                    ),
                            ),
                            const SizedBox(height: 6),
                            const SizedBox(
                              width: 176,
                              child: Text(
                                'Shown 2 x 2, so a seam would show. Apply also makes the normal, roughness and occlusion maps.',
                                style: HuskText.readout,
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(width: 20),
                        Expanded(
                          child: Column(
                            children: [
                              _slider(
                                _countLabels[r.pattern] ?? 'Count',
                                r.count.toDouble(),
                                low.toDouble(),
                                high.toDouble(),
                                (v) => _change(_copy(r, count: v.round())),
                                digits: 0,
                                divisions: high - low,
                              ),
                              if (uses.contains('mortar'))
                                _slider(
                                  _mortarLabel(r.pattern),
                                  r.mortar,
                                  0,
                                  0.45,
                                  (v) => _change(_copy(r, mortar: v)),
                                ),
                              if (uses.contains('smooth'))
                                _slider(
                                  'Soft edges',
                                  r.smooth,
                                  0,
                                  1,
                                  (v) => _change(_copy(r, smooth: v)),
                                ),
                              if (uses.contains('bias'))
                                _slider(
                                  'Colour bias',
                                  r.bias,
                                  -1,
                                  1,
                                  (v) => _change(_copy(r, bias: v)),
                                ),
                              if (uses.contains('distortion'))
                                _slider(
                                  'Distortion',
                                  r.distortion,
                                  0,
                                  20,
                                  (v) => _change(_copy(r, distortion: v)),
                                  digits: 1,
                                ),
                              if (uses.contains('detail'))
                                _slider(
                                  r.pattern == 'magic' ? 'Depth' : 'Detail',
                                  r.detail,
                                  0,
                                  8,
                                  (v) => _change(_copy(r, detail: v)),
                                  digits: 1,
                                ),
                              if (uses.contains('roughness'))
                                _slider(
                                  _roughLabel(r.pattern),
                                  r.roughness,
                                  0,
                                  1,
                                  (v) => _change(_copy(r, roughness: v)),
                                ),
                              if (uses.contains('seed'))
                                _slider(
                                  'Seed',
                                  r.seed.toDouble(),
                                  1,
                                  99,
                                  (v) => _change(_copy(r, seed: v.round())),
                                  digits: 0,
                                  divisions: 98,
                                ),
                              _slider(
                                'Bumps',
                                r.bump,
                                0,
                                1,
                                (v) => _change(_copy(r, bump: v)),
                              ),
                              _slider(
                                'Shine',
                                r.shine,
                                0,
                                1,
                                (v) => _change(_copy(r, shine: v)),
                              ),
                            ],
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 12),
                    for (var i = 0; i < colourLabels.length; i++)
                      _colour(colourLabels[i], colours[i], setColour[i]),
                  ],
                ),
              ),
            ),
            const Divider(height: 1, color: HuskColors.border),
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 12, 24, 16),
              child: Row(
                children: [
                  const Text('Size', style: HuskText.readout),
                  const SizedBox(width: 8),
                  for (final size in _sizes)
                    Padding(
                      padding: const EdgeInsets.only(right: 6),
                      child: ChoiceChip(
                        label: Text('$size'),
                        selected: r.size == size,
                        onSelected: (_) => _change(_copy(r, size: size)),
                      ),
                    ),
                  const Spacer(),
                  FilledButton(
                    onPressed: _working ? null : _apply,
                    child: Text(_working ? 'Working...' : 'Apply to the active object'),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}