use super::{DrawOrder, PaintOperation, Primitive, buffer_bytes};
use crate::{
    Bounds, ContentMask, MonochromeSprite, Path, Point, PolychromeSprite, Quad, ScaledPixels,
    Underline,
};

/// One constant buffer per blur scope. The shader expands each primitive instance.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub(crate) struct GpuTrailParams {
    pub displacement: Point<ScaledPixels>,
    pub gain: f32,
    pub samples: u32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct GpuTrail {
    pub order: DrawOrder,
    pub bounds: Bounds<ScaledPixels>,
    pub params: GpuTrailParams,
    pub quads: Vec<Quad>,
    pub underlines: Vec<Underline>,
    pub mono: Vec<MonochromeSprite>,
    pub poly: Vec<PolychromeSprite>,
    pub paths: Vec<Path<ScaledPixels>>,
}

impl GpuTrail {
    #[cfg(feature = "frame-profiler")]
    pub(crate) fn len(&self) -> usize {
        self.quads.len()
            + self.underlines.len()
            + self.mono.len()
            + self.poly.len()
            + self.paths.len()
    }
}

#[derive(Default)]
pub(crate) struct GpuTrails {
    batches: Vec<GpuTrail>,
    order: Vec<usize>,
}

impl GpuTrails {
    pub(super) fn buffer_bytes(&self) -> usize {
        buffer_bytes(&self.batches)
            + buffer_bytes(&self.order)
            + self
                .batches
                .iter()
                .map(|batch| {
                    buffer_bytes(&batch.quads)
                        + buffer_bytes(&batch.underlines)
                        + buffer_bytes(&batch.mono)
                        + buffer_bytes(&batch.poly)
                        + buffer_bytes(&batch.paths)
                        + batch
                            .paths
                            .iter()
                            .map(|path| buffer_bytes(&path.vertices))
                            .sum::<usize>()
                })
                .sum::<usize>()
    }

    pub(super) fn clear(&mut self) {
        for &index in &self.order {
            let batch = &mut self.batches[index];
            batch.quads.clear();
            batch.underlines.clear();
            batch.mono.clear();
            batch.poly.clear();
            batch.paths.clear();
        }
        self.order.clear();
    }

    fn slot(&mut self) -> (usize, &mut GpuTrail) {
        let index = self.order.len();
        if index == self.batches.len() {
            self.batches.push(GpuTrail::default());
        }
        (index, &mut self.batches[index])
    }

    pub(super) fn push(
        &mut self,
        operations: &[PaintOperation],
        displacement: Point<ScaledPixels>,
        clip: Bounds<ScaledPixels>,
        length: f32,
        scale: f32,
        include_large_quads: bool,
    ) -> Option<(usize, &mut GpuTrail)> {
        if clip.is_empty() {
            return None;
        }
        let (index, batch) = self.slot();
        let mut bounds: Option<Bounds<ScaledPixels>> = None;
        for operation in operations {
            // A nested scope has its own trail. Its original primitives are still eligible.
            let PaintOperation::Primitive(primitive) = operation else {
                continue;
            };
            let mask = ContentMask {
                bounds: primitive.content_mask().bounds.intersect(&clip),
            };
            let original = *primitive.bounds();
            let coverage = original
                .union(&(original + displacement))
                .intersect(&mask.bounds);
            if coverage.is_empty() {
                continue;
            }
            match primitive {
                Primitive::Quad(quad)
                    if include_large_quads
                        || original.size.height.min(original.size.width)
                            <= ScaledPixels(24. * scale) =>
                {
                    batch.quads.push(Quad {
                        content_mask: mask,
                        ..quad.clone()
                    });
                }
                Primitive::Underline(line) => batch.underlines.push(Underline {
                    content_mask: mask,
                    ..line.clone()
                }),
                Primitive::MonochromeSprite(sprite) => batch.mono.push(MonochromeSprite {
                    content_mask: mask,
                    ..sprite.clone()
                }),
                Primitive::PolychromeSprite(sprite) => batch.poly.push(PolychromeSprite {
                    content_mask: mask,
                    ..sprite.clone()
                }),
                Primitive::Path(path) => {
                    let mut path = path.clone();
                    path.content_mask = mask;
                    batch.paths.push(path);
                }
                _ => continue,
            }
            bounds = Some(bounds.map_or(coverage, |bounds| bounds.union(&coverage)));
        }
        batch.bounds = bounds?;
        batch.params = GpuTrailParams {
            displacement,
            gain: (length / 16.).max(1.),
            samples: (length / 3.).ceil().clamp(3., 12.) as u32,
        };
        // Group atlas draws by texture. Sort only when more than one texture is present.
        if let Some(first) = batch.mono.first()
            && batch
                .mono
                .iter()
                .any(|sprite| sprite.tile.texture_id != first.tile.texture_id)
        {
            batch
                .mono
                .sort_unstable_by_key(|sprite| sprite.tile.texture_id.index);
        }
        if let Some(first) = batch.poly.first()
            && batch
                .poly
                .iter()
                .any(|sprite| sprite.tile.texture_id != first.tile.texture_id)
        {
            batch
                .poly
                .sort_unstable_by_key(|sprite| sprite.tile.texture_id.index);
        }
        self.order.push(index);
        Some((index, &mut self.batches[index]))
    }

    pub(super) fn replay(&mut self, previous: &Self, index: usize) -> (usize, &mut GpuTrail) {
        let source = &previous.batches[index];
        let (index, batch) = self.slot();
        batch.bounds = source.bounds;
        batch.params = source.params;
        batch.quads.clone_from(&source.quads);
        batch.underlines.clone_from(&source.underlines);
        batch.mono.clone_from(&source.mono);
        batch.poly.clone_from(&source.poly);
        batch.paths.clone_from(&source.paths);
        self.order.push(index);
        (index, &mut self.batches[index])
    }

    pub(super) fn finish(&mut self) {
        self.order
            .sort_unstable_by_key(|&index| (self.batches[index].order, index));
    }

    pub(super) fn ordered(&self, index: usize) -> Option<&GpuTrail> {
        self.order.get(index).map(|&index| &self.batches[index])
    }

    #[cfg(feature = "frame-profiler")]
    pub(super) fn primitive_count(&self) -> usize {
        self.order
            .iter()
            .map(|&index| self.batches[index].len())
            .sum()
    }
}
