use super::*;

/// Vanilla `DomainWarpFunction.EXPECTED_VALUE_TO_VOLUME_COST_RATIO`.
const EXPECTED_VALUE_TO_VOLUME_COST_RATIO: i64 = 16;

fn should_sample_naively(original: DensityVolume, min: [i32; 3], max: [i32; 3]) -> bool {
    let sx = i64::from(max[0]) - i64::from(min[0]) + 1;
    let sy = i64::from(max[1]) - i64::from(min[1]) + 1;
    let sz = i64::from(max[2]) - i64::from(min[2]) + 1;
    if sx > i64::from(i32::MAX) || sy > i64::from(i32::MAX) || sz > i64::from(i32::MAX) {
        return true;
    }
    match sx.checked_mul(sy).and_then(|v| v.checked_mul(sz)) {
        Some(count) => {
            count > i64::from(i32::MAX)
                || count
                    > (original.size() as i64).saturating_mul(EXPECTED_VALUE_TO_VOLUME_COST_RATIO)
        }
        None => true,
    }
}

/// Vanilla `DomainWarpFunction.ConstOffsetSampler`: shifts the sampled volume or
/// point by constant integer offsets truncated toward zero.
#[derive(Clone, Debug)]
pub struct ConstDomainWarpSampler {
    pub input: Arc<dyn DensitySampler>,
    pub offset: [i32; 3],
}
impl DensitySampler for ConstDomainWarpSampler {
    fn sample_value(
        &self,
        context: &mut SamplerContext,
        position: [i32; 3],
    ) -> Result<f32, SampleError> {
        let shifted = [
            position[0].wrapping_add(self.offset[0]),
            position[1].wrapping_add(self.offset[1]),
            position[2].wrapping_add(self.offset[2]),
        ];
        self.input.sample_value(context, shifted)
    }

    fn sample_volume(
        &self,
        context: &mut SamplerContext,
        buffer: &mut [f32],
        volume: DensityVolume,
    ) -> Result<(), SampleError> {
        check_buffer(buffer, volume)?;
        let minimum = volume.minimum();
        let shifted = DensityVolume::new(
            volume.sizes().map(|size| size as i32),
            [
                minimum[0].wrapping_add(self.offset[0]),
                minimum[1].wrapping_add(self.offset[1]),
                minimum[2].wrapping_add(self.offset[2]),
            ],
            volume.steps(),
        )?;
        self.input.sample_volume(context, buffer, shifted)
    }
}

/// Vanilla `DomainWarpFunction.FlatXzSampler`: warps X and Z for a Y-independent
/// input sampler, fixing input Y to 0.
#[derive(Clone, Debug)]
pub struct FlatXzDomainWarpSampler {
    pub input: Arc<dyn DensitySampler>,
    pub offset_x: Arc<dyn DensitySampler>,
    pub offset_z: Arc<dyn DensitySampler>,
}
impl DensitySampler for FlatXzDomainWarpSampler {
    fn sample_value(
        &self,
        context: &mut SamplerContext,
        position: [i32; 3],
    ) -> Result<f32, SampleError> {
        let offset_x = self.offset_x.sample_value(context, position)? as i32;
        let offset_z = self.offset_z.sample_value(context, position)? as i32;
        self.input.sample_value(
            context,
            [
                position[0].wrapping_add(offset_x),
                0,
                position[2].wrapping_add(offset_z),
            ],
        )
    }

    fn sample_volume(
        &self,
        context: &mut SamplerContext,
        buffer: &mut [f32],
        volume: DensityVolume,
    ) -> Result<(), SampleError> {
        check_buffer(buffer, volume)?;
        let count = volume.size();
        if count == 0 {
            return Ok(());
        }
        let [sx, sy, sz] = volume.sizes();
        let mut coords = vec![0i32; count * 2];
        let mut min_x = i32::MAX;
        let mut max_x = i32::MIN;
        let mut min_z = i32::MAX;
        let mut max_z = i32::MIN;

        self.offset_x.sample_volume(context, buffer, volume)?;
        let mut i = 0;
        for _z in 0..sz {
            for x in 0..sx {
                let block_x = volume.block(Axis::X, x).unwrap();
                for _y in 0..sy {
                    let input_x = block_x.wrapping_add(buffer[i] as i32);
                    min_x = min_x.min(input_x);
                    max_x = max_x.max(input_x);
                    coords[i * 2] = input_x;
                    i += 1;
                }
            }
        }

        self.offset_z.sample_volume(context, buffer, volume)?;
        i = 0;
        for z in 0..sz {
            let block_z = volume.block(Axis::Z, z).unwrap();
            for _x in 0..sx {
                for _y in 0..sy {
                    let input_z = block_z.wrapping_add(buffer[i] as i32);
                    min_z = min_z.min(input_z);
                    max_z = max_z.max(input_z);
                    coords[i * 2 + 1] = input_z;
                    i += 1;
                }
            }
        }

        if should_sample_naively(volume, [min_x, 0, min_z], [max_x, 0, max_z]) {
            for index in 0..count {
                buffer[index] = self
                    .input
                    .sample_value(context, [coords[index * 2], 0, coords[index * 2 + 1]])?;
            }
            return Ok(());
        }

        let input_sx = (max_x - min_x + 1) as usize;
        let input_sz = (max_z - min_z + 1) as usize;
        let input_volume = DensityVolume::new(
            [input_sx as i32, 1, input_sz as i32],
            [min_x, 0, min_z],
            [1, 1, 1],
        )?;
        context.with_buffer(input_volume.size(), |context, input_buffer| {
            self.input
                .sample_volume(context, input_buffer, input_volume)?;
            for index in 0..count {
                let rx = (coords[index * 2] - min_x) as usize;
                let rz = (coords[index * 2 + 1] - min_z) as usize;
                let input_index = rx + rz * input_sx;
                buffer[index] = input_buffer[input_index];
            }
            Ok(())
        })
    }
}

/// Vanilla `DomainWarpFunction.Sampler`: warps X, Y, and Z coordinates by
/// evaluating offset density functions with truncation toward zero.
#[derive(Clone, Debug)]
pub struct DomainWarpSampler {
    pub input: Arc<dyn DensitySampler>,
    pub offset_x: Arc<dyn DensitySampler>,
    pub offset_y: Arc<dyn DensitySampler>,
    pub offset_z: Arc<dyn DensitySampler>,
}
impl DensitySampler for DomainWarpSampler {
    fn sample_value(
        &self,
        context: &mut SamplerContext,
        position: [i32; 3],
    ) -> Result<f32, SampleError> {
        let offset_x = self.offset_x.sample_value(context, position)? as i32;
        let offset_y = self.offset_y.sample_value(context, position)? as i32;
        let offset_z = self.offset_z.sample_value(context, position)? as i32;
        self.input.sample_value(
            context,
            [
                position[0].wrapping_add(offset_x),
                position[1].wrapping_add(offset_y),
                position[2].wrapping_add(offset_z),
            ],
        )
    }

    fn sample_volume(
        &self,
        context: &mut SamplerContext,
        buffer: &mut [f32],
        volume: DensityVolume,
    ) -> Result<(), SampleError> {
        check_buffer(buffer, volume)?;
        let count = volume.size();
        if count == 0 {
            return Ok(());
        }
        let [sx, sy, sz] = volume.sizes();
        let mut coords = vec![0i32; count * 3];
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut min_z = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        let mut max_z = i32::MIN;

        self.offset_x.sample_volume(context, buffer, volume)?;
        let mut i = 0;
        for _z in 0..sz {
            for x in 0..sx {
                let block_x = volume.block(Axis::X, x).unwrap();
                for _y in 0..sy {
                    let input_x = block_x.wrapping_add(buffer[i] as i32);
                    min_x = min_x.min(input_x);
                    max_x = max_x.max(input_x);
                    coords[i * 3] = input_x;
                    i += 1;
                }
            }
        }

        self.offset_y.sample_volume(context, buffer, volume)?;
        i = 0;
        for _z in 0..sz {
            for _x in 0..sx {
                for y in 0..sy {
                    let block_y = volume.block(Axis::Y, y).unwrap();
                    let input_y = block_y.wrapping_add(buffer[i] as i32);
                    min_y = min_y.min(input_y);
                    max_y = max_y.max(input_y);
                    coords[i * 3 + 1] = input_y;
                    i += 1;
                }
            }
        }

        self.offset_z.sample_volume(context, buffer, volume)?;
        i = 0;
        for z in 0..sz {
            let block_z = volume.block(Axis::Z, z).unwrap();
            for _x in 0..sx {
                for _y in 0..sy {
                    let input_z = block_z.wrapping_add(buffer[i] as i32);
                    min_z = min_z.min(input_z);
                    max_z = max_z.max(input_z);
                    coords[i * 3 + 2] = input_z;
                    i += 1;
                }
            }
        }

        if should_sample_naively(volume, [min_x, min_y, min_z], [max_x, max_y, max_z]) {
            for index in 0..count {
                buffer[index] = self.input.sample_value(
                    context,
                    [
                        coords[index * 3],
                        coords[index * 3 + 1],
                        coords[index * 3 + 2],
                    ],
                )?;
            }
            return Ok(());
        }

        let input_sx = (max_x - min_x + 1) as usize;
        let input_sy = (max_y - min_y + 1) as usize;
        let input_sz = (max_z - min_z + 1) as usize;
        let input_volume = DensityVolume::new(
            [input_sx as i32, input_sy as i32, input_sz as i32],
            [min_x, min_y, min_z],
            [1, 1, 1],
        )?;
        context.with_buffer(input_volume.size(), |context, input_buffer| {
            self.input
                .sample_volume(context, input_buffer, input_volume)?;
            for index in 0..count {
                let rx = (coords[index * 3] - min_x) as usize;
                let ry = (coords[index * 3 + 1] - min_y) as usize;
                let rz = (coords[index * 3 + 2] - min_z) as usize;
                let input_index = (rx + rz * input_sx) * input_sy + ry;
                buffer[index] = input_buffer[input_index];
            }
            Ok(())
        })
    }
}
