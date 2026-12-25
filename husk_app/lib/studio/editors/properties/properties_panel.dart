import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:husk_app/src/rust/api/simple.dart'
show BoneLimit, ObjectMaterial, ObjectTransform, WorldSettings;
import 'package:husk_app/studio/state/studio_actions.dart';
import 'package:husk_app/studio/state/studio_controller.dart';
import 'package:husk_app/ui/husk_theme.dart';
import 'package:husk_app/ui/messages.dart';
import 'package:husk_app/ui/widgets/collapsible_section.dart';
import 'package:husk_app/ui/widgets/readout_row.dart';
import 'package:husk_app/ui/widgets/number_field.dart';
import 'package:husk_app/studio/editors/properties/generate_texture_dialog.dart';

/// The Properties editor: collapsible sections for whatever is active,
/// each with one clear job. More sections (and tabs, once there are several
/// kinds of thing to inspect) arrive with the sections they belong to.
class PropertiesPanel extends StatelessWidget {
  const PropertiesPanel({super.key, required this.actions});

  final StudioActions actions;

  @override
  Widget build(BuildContext context) {
    final studio = actions.studio;
    return ListenableBuilder(
      listenable: studio,
      builder: (context, _) {
        return ListView(
                    children: [
            CollapsibleSection(
              title: 'Transform',
              child: _TransformSection(studio: studio),
            ),
              if (studio.activeLight != null)
              CollapsibleSection(
                title: 'Light',
                child: _LightSection(studio: studio),
              )
            else if (studio.activeCameraFov == null)
              CollapsibleSection(
                title: 'Material',
                child: _MaterialSection(studio: studio, actions: actions),
              )
            else
              CollapsibleSection(
                title: 'Camera',
                child: _CameraSection(studio: studio),
              ),
            CollapsibleSection(
              title: 'Lock',
              child: _LockSection(actions: actions),
            ),
            CollapsibleSection(
              title: 'Skeleton',
              child: _SkeletonSection(studio: studio),
            ),
            CollapsibleSection(
              title: 'Skin weights',
              child: _WeightsSection(actions: actions),
            ),
            CollapsibleSection(
              title: 'Posing',
              child: _PosingSection(actions: actions),
            ),
            CollapsibleSection(
              title: 'Roll (twist)',
              child: _RollSection(studio: studio),
            ),
            CollapsibleSection(
              title: 'Limits',
              child: _LimitsSection(studio: studio),
            ),
            CollapsibleSection(
              title: 'Output',
            child: _OutputSection(studio: studio),
            ),
            CollapsibleSection(
              title: 'World',
                child: _WorldSection(studio: studio),
            ),
            CollapsibleSection(
              title: 'Danger zone',
              initiallyExpanded: false,
              titleColor: HuskColors.error,
              child: _DangerSection(actions: actions),
            ),
          ],
        );
      },
    );
  }
}

/// A typed number as a whole number the engine can take (never negative).
int _whole(double value) => value.round().clamp(0, 100000);

/// What the finished video looks like: its shape, size and frame rate. The
/// scene camera frames its shot for this shape.
class _OutputSection extends StatelessWidget {
  const _OutputSection({required this.studio});

  final StudioController studio;

  @override
  Widget build(BuildContext context) {
    final (width, height, fps) = studio.outputSettings;

    Widget preset(String label, int w, int h) => Expanded(
          child: ElevatedButton(
            onPressed: () => studio.setOutputSettings(w, h, fps),
            child: Text(label),
          ),
        );

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            preset('16:9', 1920, 1080),
            const SizedBox(width: 6),
            preset('9:16', 1080, 1920),
            const SizedBox(width: 6),
            preset('1:1', 1080, 1080),
          ],
        ),
        const SizedBox(height: 10),
        Row(
          children: [
            Expanded(
              child: NumberField(
                label: 'W',
                value: width.toDouble(),
                onChanged: (v) => studio.setOutputSettings(_whole(v), height, fps),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'H',
                value: height.toDouble(),
                onChanged: (v) => studio.setOutputSettings(width, _whole(v), fps),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'fps',
                value: fps.toDouble(),
                onChanged: (v) => studio.setOutputSettings(width, height, _whole(v)),
              ),
            ),
          ],
        ),
        const SizedBox(height: 6),
        Text(
          'Video: $width x $height at $fps frames per second',
          style: HuskText.readout,
        ),
      ],
    );
  }
}

/// The colours offered for the background: Husk's own dark, blacks and
/// greys, white, a sky blue and a warm sand.
const List<Color> _backgroundSwatches = [
  Color(0xFF0D0D14),
  Color(0xFF000000),
  Color(0xFF2D2D2D),
  Color(0xFF808080),
  Color(0xFFE8E8E8),
  Color(0xFFFFFFFF),
  Color(0xFF87B5E8),
  Color(0xFFF1C27D),
];

/// The space around the objects: the background colour, how strong the
/// soft studio light on surfaces is, and how strong the studio reflections
/// are. It belongs to the whole scene, not to the active object.
class _WorldSection extends StatelessWidget {
  const _WorldSection({required this.studio});

  final StudioController studio;

  @override
  Widget build(BuildContext context) {
    final world = studio.world;
    final (r, g, b) = world.background;
    final (tr, tg, tb) = world.backgroundTop;

    void change({
      (double, double, double)? background,
      (double, double, double)? backgroundTop,
      bool? gradient,
      double? ambient,
      double? reflections,
      bool? shadows,
      double? shadowDarkness,
      double? shadowSoftness,
    }) {
      studio.setWorld(
        WorldSettings(
          background: background ?? world.background,
          ambient: ambient ?? world.ambient,
          reflections: reflections ?? world.reflections,
          backgroundTop: backgroundTop ?? world.backgroundTop,
          gradient: gradient ?? world.gradient,
          shadows: shadows ?? world.shadows,
          shadowDarkness: shadowDarkness ?? world.shadowDarkness,
          shadowSoftness: shadowSoftness ?? world.shadowSoftness,
        ),
      );
    }

    Widget strength(String label, double value, ValueChanged<double> onChanged) {
      return Row(
        children: [
          SizedBox(width: 74, child: Text(label, style: HuskText.readout)),
          Expanded(
            child: Slider(
              value: value.clamp(0.0, 2.0),
              min: 0,
              max: 2,
              onChanged: onChanged,
            ),
          ),
          SizedBox(
            width: 36,
            child: Text(
              value.toStringAsFixed(2),
              textAlign: TextAlign.right,
              style: HuskText.readout,
            ),
          ),
        ],
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          world.gradient ? 'Bottom colour' : 'Background',
          style: HuskText.readout,
        ),
        const SizedBox(height: 6),
        Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            for (final swatch in _backgroundSwatches)
              _Swatch(
                color: swatch,
                onTap: () => change(background: (swatch.r, swatch.g, swatch.b)),
              ),
          ],
        ),
        const SizedBox(height: 10),
        Row(
          children: [
            Expanded(
              child: NumberField(
                label: 'R',
                labelColor: HuskColors.error,
                value: (r * 255).roundToDouble(),
                onChanged: (v) =>
                    change(background: (v.clamp(0.0, 255.0) / 255, g, b)),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'G',
                labelColor: HuskColors.success,
                value: (g * 255).roundToDouble(),
                onChanged: (v) =>
                    change(background: (r, v.clamp(0.0, 255.0) / 255, b)),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'B',
                labelColor: HuskColors.blue,
                value: (b * 255).roundToDouble(),
                onChanged: (v) =>
                    change(background: (r, g, v.clamp(0.0, 255.0) / 255)),
              ),
            ),
          ],
        ),
        const SizedBox(height: 10),
                Row(
          children: [
            const Expanded(
              child: Text(
                'Gradient background',
                style: TextStyle(fontSize: 13),
              ),
            ),
            Switch(
              value: world.gradient,
              onChanged: (on) => change(gradient: on),
            ),
          ],
        ),
        if (world.gradient) ...[
          const Text('Top colour', style: HuskText.readout),
          const SizedBox(height: 6),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final swatch in _backgroundSwatches)
                _Swatch(
                  color: swatch,
                  onTap: () => change(
                    backgroundTop: (swatch.r, swatch.g, swatch.b),
                  ),
                ),
            ],
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              Expanded(
                child: NumberField(
                  label: 'R',
                  labelColor: HuskColors.error,
                  value: (tr * 255).roundToDouble(),
                  onChanged: (v) => change(
                    backgroundTop: (v.clamp(0.0, 255.0) / 255, tg, tb),
                  ),
                ),
              ),
              const SizedBox(width: 6),
              Expanded(
                child: NumberField(
                  label: 'G',
                  labelColor: HuskColors.success,
                  value: (tg * 255).roundToDouble(),
                  onChanged: (v) => change(
                    backgroundTop: (tr, v.clamp(0.0, 255.0) / 255, tb),
                  ),
                ),
              ),
              const SizedBox(width: 6),
              Expanded(
                child: NumberField(
                  label: 'B',
                  labelColor: HuskColors.blue,
                  value: (tb * 255).roundToDouble(),
                  onChanged: (v) => change(
                    backgroundTop: (tr, tg, v.clamp(0.0, 255.0) / 255),
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 10),
        ],
        strength('Ambient', world.ambient, (v) => change(ambient: v)),
        strength('Reflections', world.reflections, (v) => change(reflections: v)),
        const SizedBox(height: 6),
        Row(
          children: [
            const Expanded(
              child: Text('Shadows', style: TextStyle(fontSize: 13)),
            ),
            Switch(
              value: world.shadows,
              onChanged: (on) => change(shadows: on),
            ),
          ],
        ),
        if (world.shadows) ...[
          _LabelledSlider(
            label: 'Darkness',
            value: world.shadowDarkness,
            onChanged: (v) => change(shadowDarkness: v),
          ),
          _LabelledSlider(
            label: 'Softness',
            value: (world.shadowSoftness - 0.5) / 3.5,
            onChanged: (v) => change(shadowSoftness: 0.5 + v * 3.5),
          ),
        ],
      ],
    );
  }
}

class _CameraSection extends StatelessWidget {
  const _CameraSection({required this.studio});

  final StudioController studio;

  @override
  Widget build(BuildContext context) {
    final fov = studio.activeCameraFov ?? 35.0;
    return Row(
      children: [
        const SizedBox(
          width: 84,
          child: Text('Field of view', style: HuskText.readout),
        ),
        Expanded(
          child: Slider(
            value: fov.clamp(10.0, 120.0),
            min: 10,
            max: 120,
            onChanged: studio.setActiveCameraFov,
          ),
        ),
        SizedBox(
          width: 40,
          child: Text(
            '${fov.round()}°',
            textAlign: TextAlign.right,
            style: HuskText.readout,
          ),
        ),
      ],
    );
  }
}

/// The colours offered as one-tap swatches: Husk's own, then neutrals and
/// earth tones.
const List<Color> _swatches = [
  Color(0xFFF97316),
  Color(0xFF3B82F6),
  Color(0xFF22C55E),
  Color(0xFFEF4444),
  Color(0xFFE8E8E8),
  Color(0xFF6B6B6B),
  Color(0xFF8B8680),
  Color(0xFF8B5A2B),
  Color(0xFFD9A066),
  Color(0xFFC68642),
  Color(0xFFF1C27D),
  Color(0xFF3B2A20),
];

class _MaterialSection extends StatelessWidget {
  const _MaterialSection({required this.studio, required this.actions});

  final StudioActions actions;
  final StudioController studio;

  @override
  Widget build(BuildContext context) {
    final material = studio.activeMaterial;
    final (r, g, b) = material.baseColor;

    void change({
      (double, double, double)? color,
      double? roughness,
      double? metalness,
    }) {
      studio.setActiveMaterial(
        ObjectMaterial(
          baseColor: color ?? material.baseColor,
          roughness: roughness ?? material.roughness,
          metalness: metalness ?? material.metalness,
        ),
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const Text('Colour', style: HuskText.readout),
        const SizedBox(height: 6),
        Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            for (final swatch in _swatches)
              _Swatch(
                color: swatch,
                onTap: () => change(color: (swatch.r, swatch.g, swatch.b)),
              ),
          ],
        ),
        const SizedBox(height: 10),
        Row(
          children: [
            Expanded(
              child: NumberField(
                label: 'R',
                labelColor: HuskColors.error,
                value: (r * 255).roundToDouble(),
                onChanged: (v) => change(color: (v.clamp(0.0, 255.0) / 255, g, b)),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'G',
                labelColor: HuskColors.success,
                value: (g * 255).roundToDouble(),
                onChanged: (v) => change(color: (r, v.clamp(0.0, 255.0) / 255, b)),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'B',
                labelColor: HuskColors.blue,
                value: (b * 255).roundToDouble(),
                onChanged: (v) => change(color: (r, g, v.clamp(0.0, 255.0) / 255)),
              ),
            ),
          ],
        ),
        const SizedBox(height: 10),
        _LabelledSlider(
          label: 'Roughness',
          value: material.roughness,
          onChanged: (v) => change(roughness: v),
        ),
        _LabelledSlider(
          label: 'Metalness',
          value: material.metalness,
          onChanged: (v) => change(metalness: v),
        ),
        const SizedBox(height: 10),
           _UnwrapControls(
          studio: studio,
          actions: actions,
        ),
        const SizedBox(height: 10),
        _ImageControls(
          studio: studio,
          actions: actions,
        ),
        const SizedBox(height: 10),
        _MapControls(
          studio: studio,
          actions: actions,
        ),
      ],
    );
  }
}

/// New texture coordinates for the whole object, and the checker to judge them.
class _UnwrapControls extends StatelessWidget {
  const _UnwrapControls({required this.studio, required this.actions});

  final StudioController studio;
  final StudioActions actions;

  static const List<(String, String)> _methods = [
    ('smart', 'Smart'),
    ('box', 'Box'),
    ('cylinder', 'Cylinder'),
    ('sphere', 'Sphere'),
    ('planar', 'Planar'),
  ];

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const Text('UV unwrap', style: HuskText.readout),
        const SizedBox(height: 6),
        Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            for (final (method, label) in _methods)
              ElevatedButton(
                onPressed: () => actions.unwrap(context, method),
                child: Text(label),
              ),
          ],
        ),
        Row(
          children: [
            const Expanded(
              child: Text('UV checker', style: TextStyle(fontSize: 13)),
            ),
            Switch(
              value: studio.uvChecker,
              onChanged: (_) => studio.toggleUvChecker(),
            ),
          ],
        ),
      ],
    );
  }
}

/// The image on the base colour: open one, take it off, and how it repeats and
/// slides (as Blender's Mapping node: the coordinates times the tiling, plus the
/// offset). V runs down the image, as in glTF.
class _ImageControls extends StatelessWidget {
  const _ImageControls({required this.studio, required this.actions});

  final StudioController studio;
  final StudioActions actions;

  @override
  Widget build(BuildContext context) {
    final texture = studio.activeTexture;
    final (tx, ty) = texture.tiling;
    final (ox, oy) = texture.offset;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const Text('Base colour image', style: HuskText.readout),
        const SizedBox(height: 6),
        if (texture.hasImage) ...[
          Text(
            '${texture.name} (${texture.width} x ${texture.height})',
            style: HuskText.readout,
          ),
          const SizedBox(height: 6),
        ],
        Row(
          children: [
            Expanded(
              child: ElevatedButton(
                onPressed: () => actions.openImage(context),
                child: const Text('Open image...'),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: ElevatedButton(
                onPressed:
                    texture.hasImage ? () => actions.removeImage(context) : null,
                child: const Text('Remove'),
              ),
            ),
          ],
        ),
        const SizedBox(height: 10),
        const Text('Tiling', style: HuskText.readout),
        const SizedBox(height: 4),
        Row(
          children: [
            Expanded(
              child: NumberField(
                label: 'X',
                labelColor: HuskColors.error,
                value: tx,
                onChanged: (v) => studio.setTextureMapping((v, ty), (ox, oy)),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'Y',
                labelColor: HuskColors.success,
                value: ty,
                onChanged: (v) => studio.setTextureMapping((tx, v), (ox, oy)),
              ),
            ),
          ],
        ),
        const SizedBox(height: 8),
        const Text('Offset', style: HuskText.readout),
        const SizedBox(height: 4),
        Row(
          children: [
            Expanded(
              child: NumberField(
                label: 'X',
                labelColor: HuskColors.error,
                value: ox,
                onChanged: (v) => studio.setTextureMapping((tx, ty), (v, oy)),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'Y',
                labelColor: HuskColors.success,
                value: oy,
                onChanged: (v) => studio.setTextureMapping((tx, ty), (ox, v)),
              ),
            ),
          ],
        ),
      ],
    );
  }
}

/// The extra maps of the material: normal, roughness, metalness, occlusion and
/// emission, each with its own picture. Roughness reads the picture's green
/// channel and metalness its blue one, so grey pictures work; a picture packed the
/// glTF way can go into both.
class _MapControls extends StatelessWidget {
  const _MapControls({required this.studio, required this.actions});

  final StudioController studio;
  final StudioActions actions;

  static const List<(String, String)> _kinds = [
    ('normal', 'Normal map'),
    ('roughness', 'Roughness map'),
    ('metalness', 'Metalness map'),
    ('occlusion', 'Occlusion map'),
    ('emissive', 'Emission map'),
  ];

  @override
  Widget build(BuildContext context) {
    final maps = studio.activeMaps;

    Widget mapRow(String kind, String label) {
      final slot = maps.slots.firstWhere((entry) => entry.kind == kind);
      return Padding(
        padding: const EdgeInsets.only(bottom: 8),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              slot.hasImage
                  ? '$label: ${slot.name} (${slot.width} x ${slot.height})'
                  : '$label: none',
              style: HuskText.readout,
            ),
            const SizedBox(height: 4),
            Row(
              children: [
                Expanded(
                  child: ElevatedButton(
                    onPressed: () => actions.openMap(context, kind),
                    child: const Text('Open...'),
                  ),
                ),
                const SizedBox(width: 6),
                Expanded(
                  child: ElevatedButton(
                    onPressed: slot.hasImage
                        ? () => actions.removeMap(context, kind)
                        : null,
                    child: const Text('Remove'),
                  ),
                ),
              ],
            ),
          ],
        ),
      );
    }

    Widget strengthRow(String label, double value, ValueChanged<double> onChanged) {
      return Row(
        children: [
          SizedBox(width: 74, child: Text(label, style: HuskText.readout)),
          Expanded(
            child: Slider(
              value: value.clamp(0.0, 2.0),
              min: 0,
              max: 2,
              onChanged: onChanged,
            ),
          ),
          SizedBox(
            width: 36,
            child: Text(
              value.toStringAsFixed(2),
              textAlign: TextAlign.right,
              style: HuskText.readout,
            ),
          ),
        ],
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const Text('Material maps', style: HuskText.readout),
        const SizedBox(height: 6),
        Padding(
          padding: const EdgeInsets.only(bottom: 8),
          child: ElevatedButton(
            onPressed: () => actions.openPbrFolder(context),
            child: const Text('Load PBR folder...'),
          ),
        ),
        Padding(
          padding: const EdgeInsets.only(bottom: 8),
          child: ElevatedButton(
            onPressed: () => showGenerateTextureDialog(context, studio),
            child: const Text('Generate texture...'),
          ),
        ),
        for (final (kind, label) in _kinds) mapRow(kind, label),
        strengthRow(
          'Bumps',
          maps.normalStrength,
          (v) => studio.setMapValues(v, maps.emissionStrength),
        ),
        strengthRow(
          'Glow',
          maps.emissionStrength,
          (v) => studio.setMapValues(maps.normalStrength, v),
        ),
      ],
    );
  }
}

/// A light: its kind, colour and intensity. A sun's intensity is its
/// brightness; a point light's is its brightness one unit away, fading with
/// the square of the distance. The slider runs on a square-root scale, so
/// the small values (where most lights live) are easy to hit.
class _LightSection extends StatelessWidget {
  const _LightSection({required this.studio});

  final StudioController studio;

  @override
  Widget build(BuildContext context) {
    final light = studio.activeLight;
    if (light == null) return const SizedBox.shrink();
    final (r, g, b) = light.color;

    void change({(double, double, double)? color, double? intensity}) {
      studio.setActiveLight(
        color ?? light.color,
        intensity ?? light.intensity,
      );
    }

    final position = light.maxIntensity <= 0
        ? 0.0
        : math
            .sqrt((light.intensity / light.maxIntensity).clamp(0.0, 1.0))
            .toDouble();

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ReadoutRow(label: 'Kind', value: light.isSun ? 'Sun' : 'Point light'),
        const SizedBox(height: 8),
        const Text('Colour', style: HuskText.readout),
        const SizedBox(height: 6),
        Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            for (final swatch in _swatches)
              _Swatch(
                color: swatch,
                onTap: () => change(color: (swatch.r, swatch.g, swatch.b)),
              ),
          ],
        ),
        const SizedBox(height: 10),
        Row(
          children: [
            Expanded(
              child: NumberField(
                label: 'R',
                labelColor: HuskColors.error,
                value: (r * 255).roundToDouble(),
                onChanged: (v) => change(color: (v.clamp(0.0, 255.0) / 255, g, b)),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'G',
                labelColor: HuskColors.success,
                value: (g * 255).roundToDouble(),
                onChanged: (v) => change(color: (r, v.clamp(0.0, 255.0) / 255, b)),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'B',
                labelColor: HuskColors.blue,
                value: (b * 255).roundToDouble(),
                onChanged: (v) => change(color: (r, g, v.clamp(0.0, 255.0) / 255)),
              ),
            ),
          ],
        ),
        const SizedBox(height: 10),
        Row(
          children: [
            const SizedBox(
              width: 74,
              child: Text('Intensity', style: HuskText.readout),
            ),
            Expanded(
              child: Slider(
                value: position,
                onChanged: (v) => change(intensity: light.maxIntensity * v * v),
              ),
            ),
            SizedBox(
              width: 48,
              child: Text(
                light.intensity.toStringAsFixed(1),
                textAlign: TextAlign.right,
                style: HuskText.readout,
              ),
            ),
          ],
        ),
      ],
    );
  }
}

class _Swatch extends StatelessWidget {
  const _Swatch({required this.color, required this.onTap});

  final Color color;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(4),
      child: Container(
        width: 22,
        height: 22,
        decoration: BoxDecoration(
          color: color,
          borderRadius: BorderRadius.circular(4),
          border: Border.all(color: HuskColors.border),
        ),
      ),
    );
  }
}

class _LabelledSlider extends StatelessWidget {
  const _LabelledSlider({
    required this.label,
    required this.value,
    required this.onChanged,
  });

  final String label;
  final double value;
  final ValueChanged<double> onChanged;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        SizedBox(width: 74, child: Text(label, style: HuskText.readout)),
        Expanded(
          child: Slider(value: value.clamp(0.0, 1.0), onChanged: onChanged),
        ),
        SizedBox(
          width: 36,
          child: Text(
            value.toStringAsFixed(2),
            textAlign: TextAlign.right,
            style: HuskText.readout,
          ),
        ),
      ],
    );
  }
}

class _TransformSection extends StatelessWidget {
  const _TransformSection({required this.studio});

  final StudioController studio;

  @override
  Widget build(BuildContext context) {
final t = studio.activeTransform;
    final locked = studio.activeLocked;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _VectorRow(
          label: 'Position',
          enabled: !locked,
          value: t.position,
          onChanged: (v) => studio.setActiveTransform(
            ObjectTransform(
              position: v,
              rotationDegrees: t.rotationDegrees,
              scale: t.scale,
            ),
          ),
        ),
        _VectorRow(
          label: 'Rotation (degrees)',
          enabled: !locked,
          value: t.rotationDegrees,
          onChanged: (v) => studio.setActiveTransform(
            ObjectTransform(
              position: t.position,
              rotationDegrees: v,
              scale: t.scale,
            ),
          ),
        ),
        _VectorRow(
          label: 'Scale',
          enabled: !locked,
          value: t.scale,
          onChanged: (v) => studio.setActiveTransform(
            ObjectTransform(
              position: t.position,
              rotationDegrees: t.rotationDegrees,
              scale: v,
            ),
          ),
        ),
      ],
    );
  }
}

/// A label with three number boxes under it, for X, Y and Z.
class _VectorRow extends StatelessWidget {
  const _VectorRow({
    required this.label,
    required this.value,
    required this.onChanged,
    this.enabled = true,
  });

  final String label;
  final (double, double, double) value;
  final bool enabled;
  final ValueChanged<(double, double, double)> onChanged;

  @override
  Widget build(BuildContext context) {
    final (x, y, z) = value;
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(label, style: HuskText.readout),
          const SizedBox(height: 4),
          Row(
            children: [
              Expanded(
                child: NumberField(
                  label: 'X',
                  labelColor: HuskColors.error,
                  value: x,
                  enabled: enabled,
                  onChanged: (v) => onChanged((v, y, z)),
                ),
              ),
              const SizedBox(width: 6),
              Expanded(
                child: NumberField(
                  label: 'Y',
                  labelColor: HuskColors.success,
                  value: y,
                  enabled: enabled,
                  onChanged: (v) => onChanged((x, v, z)),
                ),
              ),
              const SizedBox(width: 6),
              Expanded(
                child: NumberField(
                  label: 'Z',
                  labelColor: HuskColors.blue,
                  value: z,
                  enabled: enabled,
                  onChanged: (v) => onChanged((x, y, v)),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// Keeps objects from being changed by accident. The padlock on each
/// Outliner row locks or unlocks one object; these buttons lock everything
/// but the active object (to work on it alone) or unlock everything.
class _LockSection extends StatelessWidget {
  const _LockSection({required this.actions});

  final StudioActions actions;

  @override
  Widget build(BuildContext context) {
    final locks = actions.studio.objectLocks;
    final lockedCount = locks.where((locked) => locked).length;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ReadoutRow(label: 'Locked', value: '$lockedCount of ${locks.length}'),
        const SizedBox(height: 8),
        ElevatedButton(
          onPressed: () => actions.lockOthers(context),
          child: const Text('Lock all others'),
        ),
        const SizedBox(height: 6),
        ElevatedButton(
          onPressed: lockedCount == 0 ? null : () => actions.unlockAll(context),
          child: const Text('Unlock all'),
        ),
      ],
    );
  }
}

class _SkeletonSection extends StatelessWidget {
  const _SkeletonSection({required this.studio});

  final StudioController studio;

  @override
  Widget build(BuildContext context) {
    final selected = studio.selectedBone;
    final parent = selected == null ? null : studio.parentOf(selected);
    final String selectedText = selected == null ? 'none' : 'bone $selected';
    final String parentText = selected == null
        ? 'none'
        : (parent == null ? 'none (root)' : 'bone $parent');
    return Column(
      children: [
        ReadoutRow(label: 'Bones', value: '${studio.boneCount}'),
        ReadoutRow(label: 'Selected', value: selectedText),
        ReadoutRow(label: 'Parent', value: parentText),
        if (selected != null)
          _BoneNameField(
            key: ValueKey(selected),
            studio: studio,
            bone: selected,
          ),
      ],
    );
  }
}


/// The name of the selected bone as a text box: Enter, or a click anywhere else,
/// applies it. A name another bone has gets a number.
class _BoneNameField extends StatefulWidget {
  const _BoneNameField({super.key, required this.studio, required this.bone});

  final StudioController studio;
  final BigInt bone;

  @override
  State<_BoneNameField> createState() => _BoneNameFieldState();
}

class _BoneNameFieldState extends State<_BoneNameField> {
  final TextEditingController _controller = TextEditingController();
  final FocusNode _focus = FocusNode();

  @override
  void initState() {
    super.initState();
    _focus.addListener(_applyWhenLeft);
  }

  @override
  void dispose() {
    _focus.removeListener(_applyWhenLeft);
    _focus.dispose();
    _controller.dispose();
    super.dispose();
  }

  void _applyWhenLeft() {
    if (!_focus.hasFocus) _apply();
  }

  void _apply() {
    final current = widget.studio.boneName(widget.bone);
    if (current == null || _controller.text == current) return;
    final message = widget.studio.renameBone(widget.bone, _controller.text);
    if (message != null && mounted) showMessage(context, message);
  }

  @override
  Widget build(BuildContext context) {
    final name = widget.studio.boneName(widget.bone) ?? '';
    // Until the box is being typed in, it shows the bone's real name.
    if (!_focus.hasFocus && _controller.text != name) _controller.text = name;
    return Padding(
      padding: const EdgeInsets.only(top: 6),
      child: Row(
        children: [
          const SizedBox(
            width: 74,
            child: Text('Name', style: HuskText.readout),
          ),
          Expanded(
            child: SizedBox(
              height: 30,
              child: TextField(
                controller: _controller,
                focusNode: _focus,
                style: const TextStyle(fontSize: 12),
                decoration: const InputDecoration(
                  isDense: true,
                  border: OutlineInputBorder(),
                  contentPadding: EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 8,
                  ),
                ),
                onSubmitted: (_) => _apply(),
                onTapOutside: (_) => _focus.unfocus(),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _WeightsSection extends StatelessWidget {
  const _WeightsSection({required this.actions});

  final StudioActions actions;

  @override
  Widget build(BuildContext context) {
    final studio = actions.studio;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ReadoutRow(
          label: 'Status',
          value: studio.hasWeights ? 'computed' : 'not computed',
        ),
        const SizedBox(height: 8),
        FilledButton(
          onPressed: () => actions.computeWeights(context),
          child: const Text('Compute weights'),
        ),
      ],
    );
  }
}

class _PosingSection extends StatelessWidget {
  const _PosingSection({required this.actions});

  final StudioActions actions;

  @override
  Widget build(BuildContext context) {
    final studio = actions.studio;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            const Expanded(
              child: Text(
                'IK drag (bend a whole limb)',
                style: TextStyle(fontSize: 13),
              ),
            ),
            Switch(value: studio.ikMode, onChanged: (_) => studio.toggleIk()),
          ],
        ),
        const SizedBox(height: 8),
        ElevatedButton(
          onPressed: actions.resetPose,
          child: const Text('Reset pose'),
        ),
      ],
    );
  }
}


/// Turns the selected joint about its own bone (the way it lies from its parent),
/// in Pose Mode. For the hand this is the twist of the wrist: the twist joints of
/// the forearm follow it, and the skin twists along the forearm once the weights
/// are computed.
class _RollSection extends StatelessWidget {
  const _RollSection({required this.studio});

  final StudioController studio;

  @override
  Widget build(BuildContext context) {
    final bone = studio.selectedBone;
    if (studio.mode != 'pose') {
      return const Text(
        'Roll works in Pose Mode: pick a joint, then turn it about its own bone.',
        style: HuskText.readout,
      );
    }
    if (bone == null) {
      return const Text('Click a joint dot first.', style: HuskText.readout);
    }
    final roll = studio.boneRoll(bone);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            const SizedBox(
              width: 74,
              child: Text('Roll', style: HuskText.readout),
            ),
            Expanded(
              child: Slider(
                value: roll.clamp(-180.0, 180.0),
                min: -180,
                max: 180,
                onChanged: (value) => studio.rollBone(bone, value),
              ),
            ),
            SizedBox(
              width: 44,
              child: Text(
                '${roll.round()}°',
                textAlign: TextAlign.right,
                style: HuskText.readout,
              ),
            ),
          ],
        ),
        const SizedBox(height: 6),
        ElevatedButton(
          onPressed: roll == 0 ? null : () => studio.rollBone(bone, 0),
          child: const Text('Reset roll'),
        ),
      ],
    );
  }
}

/// How far the selected joint may turn on each of its own axes, in Pose Mode. An
/// axis that is switched on starts locked (0 to 0), as in Blender's Limit Rotation
/// constraint, and the pose is drawn inside the limits at once.
class _LimitsSection extends StatelessWidget {
  const _LimitsSection({required this.studio});

  final StudioController studio;

  @override
  Widget build(BuildContext context) {
    final bone = studio.selectedBone;
    if (studio.mode != 'pose') {
      return const Text(
        'Limits work in Pose Mode: pick a joint, then set how far it may turn on each axis.',
        style: HuskText.readout,
      );
    }
    if (bone == null) {
      return const Text('Click a joint dot first.', style: HuskText.readout);
    }
    final limit = studio.boneLimit(bone);

    void apply(String axis, (double, double)? range) {
      studio.setBoneLimit(
        bone,
        BoneLimit(
          x: axis == 'x' ? range : limit.x,
          y: axis == 'y' ? range : limit.y,
          z: axis == 'z' ? range : limit.z,
        ),
      );
    }

    Widget axisRow(String axis, Color color, (double, double)? range) {
      final on = range != null;
      final (low, high) = range ?? (0.0, 0.0);
      return Padding(
        padding: const EdgeInsets.only(bottom: 6),
        child: Row(
          children: [
            SizedBox(
              width: 18,
              child: Text(
                axis.toUpperCase(),
                style: TextStyle(fontSize: 12, color: color),
              ),
            ),
            Switch(
              value: on,
              onChanged: (value) => apply(axis, value ? (0.0, 0.0) : null),
            ),
            Expanded(
              child: NumberField(
                label: 'min',
                value: low,
                enabled: on,
                onChanged: (v) => apply(axis, (v, high)),
              ),
            ),
            const SizedBox(width: 6),
            Expanded(
              child: NumberField(
                label: 'max',
                value: high,
                enabled: on,
                onChanged: (v) => apply(axis, (low, v)),
              ),
            ),
          ],
        ),
      );
    }

    final limited = limit.x != null || limit.y != null || limit.z != null;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const Text('Degrees, on the joint\'s own axes', style: HuskText.readout),
        const SizedBox(height: 6),
        axisRow('x', HuskColors.error, limit.x),
        axisRow('y', HuskColors.success, limit.y),
        axisRow('z', HuskColors.blue, limit.z),
        const SizedBox(height: 4),
        ElevatedButton(
          onPressed: limited
                   ? () => studio.setBoneLimit(
                    bone,
                    BoneLimit(x: null, y: null, z: null),
                  )
              : null,
          child: const Text('Clear limits'),
        ),
      ],
    );
  }
}

class _DangerSection extends StatelessWidget {
  const _DangerSection({required this.actions});

  final StudioActions actions;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const Text(
          'Removes every bone, the skin weights and all keys.',
          style: HuskText.readout,
        ),
        const SizedBox(height: 8),
        ElevatedButton(
          style: ElevatedButton.styleFrom(foregroundColor: HuskColors.error),
          onPressed: () => actions.resetSkeleton(context),
          child: const Text('Reset skeleton...'),
        ),
      ],
    );
  }
}
