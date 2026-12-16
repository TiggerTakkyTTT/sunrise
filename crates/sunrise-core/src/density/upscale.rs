//! Minecraft 26.4's density-function upscaler.
use super::{DensitySampler, DensityVolume, Interval, IntervalError, SampleError, SamplerContext};
use std::sync::Arc;

/// The interpolation algorithm used on one axis by `minecraft:upscale`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum UpscaleMode {
    NearestNeighbor,
    InterpolateLinear,
    InterpolateCosine,
    InterpolateCubic,
    BSplineCubic,
}

impl UpscaleMode {
    pub const fn samples_before(self) -> i32 {
        match self {
            Self::InterpolateCubic | Self::BSplineCubic => 1,
            Self::NearestNeighbor | Self::InterpolateLinear | Self::InterpolateCosine => 0,
        }
    }

    pub const fn samples_after(self) -> i32 {
        match self {
            Self::NearestNeighbor => 0,
            Self::InterpolateLinear | Self::InterpolateCosine => 1,
            Self::InterpolateCubic | Self::BSplineCubic => 2,
        }
    }

    pub const fn sample_count(self) -> usize {
        (self.samples_before() + 1 + self.samples_after()) as usize
    }

    pub const fn exact_value_on_vertex(self) -> bool {
        !matches!(self, Self::BSplineCubic)
    }

    fn coefficients(self, alpha: f32) -> Coefficients {
        match self {
            Self::NearestNeighbor => Coefficients::new([1.0, 0.0, 0.0, 0.0], 1),
            Self::InterpolateLinear => Coefficients::new([1.0 - alpha, alpha, 0.0, 0.0], 2),
            Self::InterpolateCosine => {
                let angle = core::f32::consts::PI * alpha;
                let eased = -(crate::mth::cos(f64::from(angle)) - 1.0) / 2.0;
                Coefficients::new([1.0 - eased, eased, 0.0, 0.0], 2)
            }
            Self::InterpolateCubic => {
                let square = alpha * alpha;
                let cube = square * alpha;
                Coefficients::new(
                    [
                        -0.5 * cube + square - 0.5 * alpha,
                        1.5 * cube - 2.5 * square + 1.0,
                        -1.5 * cube + 2.0 * square + 0.5 * alpha,
                        0.5 * cube - 0.5 * square,
                    ],
                    4,
                )
            }
            Self::BSplineCubic => {
                let square = alpha * alpha;
                let cube = square * alpha;
                let one_minus = 1.0 - alpha;
                Coefficients::new(
                    [
                        (one_minus * one_minus * one_minus) / 6.0,
                        (3.0 * cube - 6.0 * square + 4.0) / 6.0,
                        (-3.0 * cube + 3.0 * square + 3.0 * alpha + 1.0) / 6.0,
                        cube / 6.0,
                    ],
                    4,
                )
            }
        }
    }

    /// Vanilla's `Upscaler.Coefficients.modifyRange` for one cell size.
    pub fn modify_range(self, input: Interval, cell_size: i32) -> Result<Interval, IntervalError> {
        let mut ranges = Vec::with_capacity(cell_size as usize);
        for offset in 0..cell_size {
            let alpha = offset as f32 / cell_size as f32;
            let coefficients = self.coefficients(alpha);
            let mut sum = Interval::exact(0.0)?;
            for coefficient in coefficients.values[..coefficients.count].iter().copied() {
                sum = sum.add_range(Interval::exact(coefficient)?.multiply_range(input));
            }
            ranges.push(sum);
        }
        Interval::encapsulating(&ranges)
    }
}

/// One axis of a 26.4 `minecraft:upscale` density function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UpscaleAxis {
    pub mode: UpscaleMode,
    pub cell_size: i32,
}

#[derive(Clone, Copy, Debug)]
struct Coefficients {
    values: [f32; 4],
    count: usize,
}

impl Coefficients {
    const NEAREST: Self = Self::new([1.0, 0.0, 0.0, 0.0], 1);

    const fn new(values: [f32; 4], count: usize) -> Self {
        Self { values, count }
    }

    fn multiply(self, samples: &[f32], start: usize, stride: usize) -> f32 {
        let mut value = self.values[0] * samples[start];
        for index in 1..self.count {
            value += self.values[index] * samples[start + index * stride];
        }
        value
    }
}

#[derive(Clone, Copy, Debug)]
struct CoefficientTable {
    values: [Coefficients; 64],
}

impl CoefficientTable {
    fn new(mode: UpscaleMode, cell_size: i32) -> Self {
        let mut values = [Coefficients::NEAREST; 64];
        for (index, value) in values.iter_mut().take(cell_size as usize).enumerate() {
            *value = mode.coefficients(index as f32 / cell_size as f32);
        }
        Self { values }
    }

    fn get(self, index: i32) -> Coefficients {
        self.values[index as usize]
    }
}

#[derive(Clone, Copy, Debug)]
struct AxisPlan {
    mode: UpscaleMode,
    exactly_aligned: bool,
    sample_count: i32,
    sample_min_block: i32,
    sample_step: i32,
    cell_output_count: i32,
    min_cell_output: i32,
    cell_size: i32,
}

impl AxisPlan {
    fn exactly_aligned(output_min: i32, output_size: i32, output_step: i32) -> Self {
        Self {
            mode: UpscaleMode::NearestNeighbor,
            exactly_aligned: true,
            sample_count: output_size,
            sample_min_block: output_min,
            sample_step: output_step,
            cell_output_count: output_size,
            min_cell_output: 0,
            cell_size: 1,
        }
    }

    /// Port of `UpscaleFunction.Axis.planUpsample` (26.4).
    fn plan(
        axis: UpscaleAxis,
        output_min: i32,
        output_size: i32,
        output_step: i32,
    ) -> Option<Self> {
        let cell_size = axis.cell_size;
        let output_step = if output_size == 1 {
            cell_size
        } else {
            output_step
        };
        let output_max =
            output_min.wrapping_add(output_size.wrapping_sub(1).wrapping_mul(output_step));
        let min_vertex_aligned = output_min.rem_euclid(cell_size) == 0;
        let max_vertex_aligned = output_max.rem_euclid(cell_size) == 0;
        let cell_divides_output = output_step.rem_euclid(cell_size) == 0;
        if cell_divides_output && min_vertex_aligned && axis.mode.exact_value_on_vertex() {
            return Some(Self::exactly_aligned(output_min, output_size, output_step));
        }

        if cell_size.rem_euclid(output_step) != 0 {
            return None;
        }

        let min_cell = output_min.div_euclid(cell_size);
        let max_cell = output_max.div_euclid(cell_size);
        let min_sample_cell = min_cell.wrapping_sub(axis.mode.samples_before());
        let max_sample_cell = max_cell.wrapping_add(
            (axis.mode.samples_after()
                - i32::from(axis.mode.exact_value_on_vertex() && max_vertex_aligned))
            .max(0),
        );
        let min_cell_block_relative = min_cell.wrapping_mul(cell_size).wrapping_sub(output_min);
        let (min_cell_output, output_cell_size) = if output_step != 1 && output_size != 1 {
            if min_cell_block_relative.rem_euclid(output_step) != 0 {
                return None;
            }
            (
                min_cell_block_relative / output_step,
                cell_size / output_step,
            )
        } else {
            (min_cell_block_relative, cell_size)
        };

        Some(Self {
            mode: axis.mode,
            exactly_aligned: false,
            sample_count: max_sample_cell
                .wrapping_sub(min_sample_cell)
                .wrapping_add(1),
            sample_min_block: min_sample_cell.wrapping_mul(cell_size),
            sample_step: cell_size,
            cell_output_count: max_cell.wrapping_sub(min_cell).wrapping_add(1),
            min_cell_output,
            cell_size: output_cell_size,
        })
    }
}

/// Vanilla 26.4's cell-grid upscaler, including its separate scalar and bulk
/// arithmetic paths.
#[derive(Clone, Debug)]
pub struct UpscaleSampler {
    input: Arc<dyn DensitySampler>,
    axes: [UpscaleAxis; 3],
}

impl UpscaleSampler {
    pub fn new(
        input: Arc<dyn DensitySampler>,
        axes: [UpscaleAxis; 3],
    ) -> Result<Self, SampleError> {
        if axes.iter().any(|axis| !(1..=64).contains(&axis.cell_size)) {
            return Err(SampleError::InvalidUpscaleCellSize);
        }
        Ok(Self { input, axes })
    }

    fn sample_and_upscale(
        &self,
        context: &mut SamplerContext,
        output: &mut [f32],
        volume: DensityVolume,
        plans: [AxisPlan; 3],
    ) -> Result<(), SampleError> {
        if plans.iter().all(|plan| plan.exactly_aligned) {
            return self.input.sample_volume(context, output, volume);
        }

        let sample_volume = DensityVolume::new(
            plans.map(|plan| plan.sample_count),
            plans.map(|plan| plan.sample_min_block),
            plans.map(|plan| plan.sample_step),
        )?;
        context.with_buffer(sample_volume.size(), |context, samples| {
            self.input.sample_volume(context, samples, sample_volume)?;
            self.upscale_cells(output, volume, plans, sample_volume, samples);
            Ok(())
        })
    }

    fn upscale_cells(
        &self,
        output: &mut [f32],
        volume: DensityVolume,
        plans: [AxisPlan; 3],
        sample_volume: DensityVolume,
        cell_samples: &[f32],
    ) {
        let tables = plans.map(|plan| CoefficientTable::new(plan.mode, plan.cell_size));
        let sample_sizes = sample_volume.sizes();
        let sample_count_y = plans[1].mode.sample_count();
        let sample_count_z = plans[2].mode.sample_count();
        let sample_stride_y = 1;
        let sample_stride_z = sample_count_y;
        let sample_stride_x = sample_count_z * sample_count_y;
        let mut samples = [0.0; 64];
        let mut scratch_x = [0.0; 16];
        let mut scratch_z = [0.0; 4];

        for cell_z in 0..plans[2].cell_output_count {
            let output_z = plans[2]
                .min_cell_output
                .wrapping_add(cell_z.wrapping_mul(plans[2].cell_size));
            for cell_x in 0..plans[0].cell_output_count {
                let output_x = plans[0]
                    .min_cell_output
                    .wrapping_add(cell_x.wrapping_mul(plans[0].cell_size));

                for sample_x in 0..plans[0].mode.sample_count() {
                    let source_x = (cell_x as usize + sample_x).min(sample_sizes[0] - 1);
                    for sample_z in 0..plans[2].mode.sample_count() {
                        let source_z = (cell_z as usize + sample_z).min(sample_sizes[2] - 1);
                        for sample_y in 0..sample_count_y {
                            let source_y = sample_y.min(sample_sizes[1] - 1);
                            let index =
                                sample_x * sample_stride_x + sample_y + sample_z * sample_stride_z;
                            samples[index] = cell_samples[sample_volume
                                .index([source_x, source_y, source_z])
                                .expect("upscale sample index is within its volume")];
                        }
                    }
                }

                for cell_y in 0..plans[1].cell_output_count {
                    if cell_y != 0 {
                        for sample_x in 0..plans[0].mode.sample_count() {
                            let source_x = (cell_x as usize + sample_x).min(sample_sizes[0] - 1);
                            for sample_z in 0..plans[2].mode.sample_count() {
                                let source_z =
                                    (cell_z as usize + sample_z).min(sample_sizes[2] - 1);
                                for sample_y in 0..sample_count_y {
                                    let source_y =
                                        (cell_y as usize + sample_y).min(sample_sizes[1] - 1);
                                    let index = sample_x * sample_stride_x
                                        + sample_y
                                        + sample_z * sample_stride_z;
                                    samples[index] = cell_samples[sample_volume
                                        .index([source_x, source_y, source_z])
                                        .expect("upscale sample index is within its volume")];
                                }
                            }
                        }
                    }
                    let output_y = plans[1]
                        .min_cell_output
                        .wrapping_add(cell_y.wrapping_mul(plans[1].cell_size));
                    Self::fill_cell(
                        output,
                        volume,
                        [output_x, output_y, output_z],
                        plans,
                        tables,
                        sample_stride_x,
                        sample_stride_y,
                        sample_stride_z,
                        &samples,
                        &mut scratch_x,
                        &mut scratch_z,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_cell(
        output: &mut [f32],
        volume: DensityVolume,
        cell_output: [i32; 3],
        plans: [AxisPlan; 3],
        tables: [CoefficientTable; 3],
        sample_stride_x: usize,
        sample_stride_y: usize,
        sample_stride_z: usize,
        samples: &[f32; 64],
        scratch_x: &mut [f32; 16],
        scratch_z: &mut [f32; 4],
    ) {
        let sizes = volume.sizes().map(|size| size as i32);
        let start: [i32; 3] = std::array::from_fn(|axis| {
            if plans[axis].cell_size == 1 {
                0
            } else {
                0.max(cell_output[axis].wrapping_neg())
            }
        });
        let end: [i32; 3] = std::array::from_fn(|axis| {
            if plans[axis].cell_size == 1 {
                0
            } else {
                plans[axis]
                    .cell_size
                    .min(sizes[axis].wrapping_sub(cell_output[axis]))
                    .wrapping_sub(1)
            }
        });
        if (0..3).any(|axis| end[axis] < start[axis]) {
            return;
        }

        for x in start[0]..=end[0] {
            let coefficient_x = tables[0].get(x);
            for index in 0..sample_stride_x {
                scratch_x[index] = coefficient_x.multiply(samples, index, sample_stride_x);
            }
            for z in start[2]..=end[2] {
                if plans[2].mode == UpscaleMode::InterpolateLinear
                    && plans[1].mode == UpscaleMode::NearestNeighbor
                {
                    let value0 = scratch_x[0];
                    let value1 = scratch_x[1];
                    let value_step = (value1 - value0) * (1.0 / plans[2].cell_size as f32);
                    scratch_z[0] = value0 + value_step * z as f32;
                } else {
                    let coefficient_z = tables[2].get(z);
                    for index in 0..sample_stride_z {
                        scratch_z[index] = coefficient_z.multiply(
                            &scratch_x[..sample_stride_x],
                            index,
                            sample_stride_z,
                        );
                    }
                }
                for y in start[1]..=end[1] {
                    let value = if plans[1].mode == UpscaleMode::NearestNeighbor {
                        scratch_z[0]
                    } else if plans[1].mode == UpscaleMode::InterpolateLinear {
                        let value0 = scratch_z[0];
                        let value1 = scratch_z[sample_stride_y];
                        let value_step = (value1 - value0) * (1.0 / plans[1].cell_size as f32);
                        value0 + value_step * y as f32
                    } else {
                        tables[1]
                            .get(y)
                            .multiply(&scratch_z[..sample_stride_z], 0, sample_stride_y)
                    };
                    let position = [
                        cell_output[0].wrapping_add(x) as usize,
                        cell_output[1].wrapping_add(y) as usize,
                        cell_output[2].wrapping_add(z) as usize,
                    ];
                    let index = volume
                        .index(position)
                        .expect("upscaled cell position is within the output volume");
                    output[index] = value;
                }
            }
        }
    }

    fn upscale_value(&self, local: [i32; 3], samples: &[f32]) -> f32 {
        let counts = self.axes.map(|axis| axis.mode.sample_count());
        let stride_y = 1;
        let stride_z = counts[1];
        let stride_x = counts[2] * counts[1];
        let mut samples_x = [0.0; 16];
        let mut samples_z = [0.0; 4];
        let coefficients_x = self.axes[0]
            .mode
            .coefficients(local[0] as f32 / self.axes[0].cell_size as f32);
        for index in 0..stride_x {
            samples_x[index] = coefficients_x.multiply(samples, index, stride_x);
        }
        let coefficients_z = self.axes[2]
            .mode
            .coefficients(local[2] as f32 / self.axes[2].cell_size as f32);
        for index in 0..stride_z {
            samples_z[index] = coefficients_z.multiply(&samples_x[..stride_x], index, stride_z);
        }
        let coefficients_y = self.axes[1]
            .mode
            .coefficients(local[1] as f32 / self.axes[1].cell_size as f32);
        coefficients_y.multiply(&samples_z[..stride_y * counts[1]], 0, stride_y)
    }
}

impl DensitySampler for UpscaleSampler {
    fn sample_value(
        &self,
        context: &mut SamplerContext,
        position: [i32; 3],
    ) -> Result<f32, SampleError> {
        let local =
            std::array::from_fn(|axis| position[axis].rem_euclid(self.axes[axis].cell_size));
        if (0..3).all(|axis| local[axis] == 0 && self.axes[axis].mode.exact_value_on_vertex()) {
            return self.input.sample_value(context, position);
        }

        let sample_minimum = std::array::from_fn(|axis| {
            position[axis].wrapping_sub(local[axis]).wrapping_sub(
                self.axes[axis]
                    .mode
                    .samples_before()
                    .wrapping_mul(self.axes[axis].cell_size),
            )
        });
        let sample_volume = DensityVolume::new(
            self.axes.map(|axis| axis.mode.sample_count() as i32),
            sample_minimum,
            self.axes.map(|axis| axis.cell_size),
        )?;
        context.with_buffer(sample_volume.size(), |context, samples| {
            self.input.sample_volume(context, samples, sample_volume)?;
            Ok(self.upscale_value(local, samples))
        })
    }

    fn sample_volume(
        &self,
        context: &mut SamplerContext,
        output: &mut [f32],
        volume: DensityVolume,
    ) -> Result<(), SampleError> {
        super::check_buffer(output, volume)?;
        let min = volume.minimum();
        let size = volume.sizes().map(|value| value as i32);
        let step = volume.steps();
        let plans = [0, 1, 2]
            .map(|axis| AxisPlan::plan(self.axes[axis], min[axis], size[axis], step[axis]));
        let [Some(x), Some(y), Some(z)] = plans else {
            let dense_size = std::array::from_fn(|axis| {
                size[axis]
                    .wrapping_sub(1)
                    .wrapping_mul(step[axis])
                    .wrapping_add(1)
            });
            let dense = DensityVolume::new(dense_size, min, [1; 3])?;
            return context.with_buffer(dense.size(), |context, dense_samples| {
                let plans = std::array::from_fn(|axis| {
                    AxisPlan::plan(self.axes[axis], min[axis], dense_size[axis], 1)
                        .expect("unit-step upscale axes always have a sample plan")
                });
                self.sample_and_upscale(context, dense_samples, dense, plans)?;
                for x in 0..size[0] as usize {
                    for z in 0..size[2] as usize {
                        for y in 0..size[1] as usize {
                            let source = dense
                                .index([
                                    x * step[0] as usize,
                                    y * step[1] as usize,
                                    z * step[2] as usize,
                                ])
                                .expect("strided upscale sample is within dense volume");
                            let target = volume
                                .index([x, y, z])
                                .expect("output index is within volume");
                            output[target] = dense_samples[source];
                        }
                    }
                }
                Ok(())
            });
        };
        self.sample_and_upscale(context, output, volume, [x, y, z])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct SquareX;
    impl DensitySampler for SquareX {
        fn sample_value(
            &self,
            _: &mut SamplerContext,
            position: [i32; 3],
        ) -> Result<f32, SampleError> {
            Ok((position[0] * position[0]) as f32)
        }
    }

    fn sampler(mode: UpscaleMode) -> UpscaleSampler {
        UpscaleSampler::new(
            Arc::new(SquareX),
            [
                UpscaleAxis { mode, cell_size: 2 },
                UpscaleAxis {
                    mode: UpscaleMode::NearestNeighbor,
                    cell_size: 1,
                },
                UpscaleAxis {
                    mode: UpscaleMode::NearestNeighbor,
                    cell_size: 1,
                },
            ],
        )
        .unwrap()
    }

    #[test]
    fn test_26_4_upscale_modes_use_their_vanilla_stencils() {
        let cases: [(UpscaleMode, f32); 5] = [
            (UpscaleMode::NearestNeighbor, 0.0),
            (UpscaleMode::InterpolateLinear, 2.0),
            (UpscaleMode::InterpolateCosine, 2.0),
            (UpscaleMode::InterpolateCubic, 1.0),
            (UpscaleMode::BSplineCubic, 7.0 / 3.0),
        ];
        for (mode, expected) in cases {
            let actual = sampler(mode)
                .sample_value(&mut SamplerContext::default(), [1, 0, 0])
                .unwrap();
            assert_eq!(actual.to_bits(), expected.to_bits(), "{mode:?}");
        }
    }

    #[test]
    fn test_26_4_upscale_bulk_linear_samples_match_the_vanilla_cell_path() {
        let sampler = sampler(UpscaleMode::InterpolateLinear);
        let volume = DensityVolume::new([1, 1, 1], [1, 0, 0], [1; 3]).unwrap();
        let mut output = [f32::NAN; 2];
        sampler
            .sample_volume(&mut SamplerContext::default(), &mut output, volume)
            .unwrap();
        assert_eq!(output[0].to_bits(), 2.0_f32.to_bits());
        assert!(output[1].is_nan(), "the unused buffer tail is preserved");
    }
}
