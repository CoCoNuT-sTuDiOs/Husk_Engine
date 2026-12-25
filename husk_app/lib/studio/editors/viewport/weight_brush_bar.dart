import 'package:flutter/material.dart';
import 'package:husk_app/studio/state/studio_actions.dart';
import 'package:husk_app/studio/state/studio_controller.dart';
import 'package:husk_app/ui/husk_theme.dart';

/// The brush settings bar under the viewport header. It only shows in Weight
/// Paint mode. The starting values are Blender's (weight 1, strength 1,
/// Mix, Accumulate off).
class WeightBrushBar extends StatelessWidget {
  const WeightBrushBar({super.key, required this.actions});

  final StudioActions actions;

  @override
  Widget build(BuildContext context) {
    final studio = actions.studio;
    return ListenableBuilder(
      listenable: studio,
      builder: (context, _) {
        if (studio.mode == 'texture_paint') return _PaintBar(studio: studio);
        if (studio.mode != 'weight_paint') return const SizedBox.shrink();
        return Container(
          height: 40,
          padding: const EdgeInsets.symmetric(horizontal: 10),
          decoration: const BoxDecoration(
            color: HuskColors.panel,
            border: Border(bottom: BorderSide(color: HuskColors.border)),
          ),
          child: SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: Row(
              children: [
                Text(
                  'Bone ${studio.selectedBone ?? BigInt.zero}',
                  style: HuskText.readout,
                ),
                const SizedBox(width: 16),
                _BrushSlider(
                  label: 'Weight',
                  text: studio.brushWeight.toStringAsFixed(2),
                  value: studio.brushWeight,
                  min: 0,
                  max: 1,
                  onChanged: studio.setBrushWeight,
                ),
                const SizedBox(width: 8),
                _BrushSlider(
                  label: 'Strength',
                  text: studio.brushStrength.toStringAsFixed(2),
                  value: studio.brushStrength,
                  min: 0,
                  max: 1,
                  onChanged: studio.setBrushStrength,
                ),
                const SizedBox(width: 8),
                _BrushSlider(
                  label: 'Radius',
                  text: '${studio.brushRadius.round()} px',
                  value: studio.brushRadius,
                  min: 5,
                  max: 200,
                  onChanged: studio.setBrushRadius,
                ),
                const SizedBox(width: 12),
                for (final entry in const [
                  ('mix', 'Mix'),
                  ('add', 'Add'),
                  ('subtract', 'Subtract'),
                  ('smooth', 'Smooth')
                ])
                  Padding(
                    padding: const EdgeInsets.only(right: 6),
                    child: ChoiceChip(
                      label: Text(entry.$2),
                      selected: studio.brushBlend == entry.$1,
                      visualDensity: VisualDensity.compact,
                      materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
                      onSelected: (_) => studio.setBrushBlend(entry.$1),
                    ),
                  ),
                const SizedBox(width: 10),
                Tooltip(
                  message:
                      'Off: a stroke never goes past the strength. '
                      'On: staying in one place keeps building up',
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const Text('Accumulate', style: HuskText.readout),
                      const SizedBox(width: 6),
                      Switch(
                        value: studio.brushAccumulate,
                        onChanged: studio.setBrushAccumulate,
                      ),
                    ],
                  ),
                ),
                const SizedBox(width: 12),
              ],
            ),
          ),
        );
      },
    );
  }
}

class _PaintBar extends StatelessWidget {
  const _PaintBar({required this.studio});

  final StudioController studio;

  static const List<(int, int, int)> _swatches = [
    (30, 30, 30),
    (240, 240, 240),
    (200, 50, 45),
    (235, 125, 35),
    (240, 205, 60),
    (70, 160, 75),
    (55, 115, 210),
    (130, 75, 45),
  ];

  Color _colour((int, int, int) c) => Color.fromARGB(255, c.$1, c.$2, c.$3);

  @override
  Widget build(BuildContext context) {
    final (r, g, b) = studio.paintColour;
    return Container(
      height: 40,
      padding: const EdgeInsets.symmetric(horizontal: 10),
      decoration: const BoxDecoration(
        color: HuskColors.panel,
        border: Border(bottom: BorderSide(color: HuskColors.border)),
      ),
      child: SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        child: Row(
          children: [
                        for (final (index, name) in studio.layers.$1.indexed)
              Padding(
                padding: const EdgeInsets.only(right: 4),
                child: ChoiceChip(
                  label: Text(studio.layers.$2[index] ? name : '$name (hidden)'),
                  selected: studio.layers.$3 == index,
                  visualDensity: VisualDensity.compact,
                  onSelected: (_) => studio.selectLayer(index),
                ),
              ),
            TextButton(
              onPressed: () {
                final reason = studio.addLayer();
                if (reason != null) {
                  ScaffoldMessenger.of(context)
                      .showSnackBar(SnackBar(content: Text(reason)));
                }
              },
              child: const Text('+ Layer'),
            ),
            if (studio.layers.$3 > 0) ...[
              TextButton(
                onPressed: () => studio.toggleLayer(studio.layers.$3),
                child: const Text('Show/Hide'),
              ),
              TextButton(
                onPressed: () => studio.deleteLayer(studio.layers.$3),
                child: const Text('Delete layer'),
              ),
            ],
            const SizedBox(width: 12),
            Container(width: 24, height: 24, color: _colour((r, g, b))),
            const SizedBox(width: 12),
            for (final swatch in _swatches)
              Padding(
                padding: const EdgeInsets.only(right: 4),
                child: InkWell(
                  onTap: () => studio.setPaintColour(swatch),
                  child: Container(width: 18, height: 18, color: _colour(swatch)),
                ),
              ),
            const SizedBox(width: 12),
            _BrushSlider(
              label: 'R',
              text: '$r',
              value: r.toDouble(),
              min: 0,
              max: 255,
              onChanged: (v) => studio.setPaintColour((v.round(), g, b)),
            ),
            _BrushSlider(
              label: 'G',
              text: '$g',
              value: g.toDouble(),
              min: 0,
              max: 255,
              onChanged: (v) => studio.setPaintColour((r, v.round(), b)),
            ),
            _BrushSlider(
              label: 'B',
              text: '$b',
              value: b.toDouble(),
              min: 0,
              max: 255,
              onChanged: (v) => studio.setPaintColour((r, g, v.round())),
            ),
            _BrushSlider(
              label: 'Strength',
              text: studio.brushStrength.toStringAsFixed(2),
              value: studio.brushStrength,
              min: 0,
              max: 1,
              onChanged: studio.setBrushStrength,
            ),
            _BrushSlider(
              label: 'Radius',
              text: '${studio.brushRadius.round()} px',
              value: studio.brushRadius,
              min: 5,
              max: 200,
              onChanged: studio.setBrushRadius,
            ),
          ],
        ),
      ),
    );
  }
}

class _BrushSlider extends StatelessWidget {
  const _BrushSlider({
    required this.label,
    required this.text,
    required this.value,
    required this.min,
    required this.max,
    required this.onChanged,
  });

  final String label;
  final String text;
  final double value;
  final double min;
  final double max;
  final ValueChanged<double> onChanged;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(label, style: HuskText.readout),
        SizedBox(
          width: 130,
          child: Slider(
            value: value.clamp(min, max).toDouble(),
            min: min,
            max: max,
            onChanged: onChanged,
          ),
        ),
        SizedBox(width: 46, child: Text(text, style: HuskText.readout)),
      ],
    );
  }
}