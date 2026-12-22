//! Bounded decoding of density registries into the immutable core graph.
//! Named registry holders and raw numeric tokens preserve compilation behavior.
use super::{anchor::VerticalAnchor, *};
use std::{collections::BTreeSet, sync::Arc};
use sunrise_core::{
    density::{
        BlendedNoise, CubicSpline, DistanceMetric, RoundMode, ShiftNoiseKind, SplinePoint,
        TilingMode, UpscaleAxis, UpscaleMode, WorldField,
        graph::{
            DensityGraph, FunctionId, GradientAnchor, GradientCoordinate, GraphBinary, GraphNode,
            GraphUnary, NoiseId,
        },
    },
    geometry::Axis,
};

pub(super) fn identifier(name: &str) -> Result<String, DecodeError> {
    let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    let valid = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c);
    if !namespace.bytes().all(valid)
        || !path.bytes().all(|c| valid(c) || c == b'/')
        || path.is_empty()
    {
        return Err(DecodeError::InvalidIdentifier(name.to_owned()));
    }
    Ok(format!("{namespace}:{path}"))
}
fn string(raw: &RawValue) -> Result<String, DecodeError> {
    Ok(serde_json::from_str(raw.get())?)
}
fn float(raw: &RawValue) -> Result<f32, DecodeError> {
    number_text(raw)?
        .parse()
        .map_err(|_| DecodeError::Field("float"))
}
fn noise_value(raw: &RawValue) -> Result<f32, DecodeError> {
    let value = float(raw)?;
    if (-1e6..=1e6).contains(&value) {
        Ok(value)
    } else {
        Err(DecodeError::Field("density value"))
    }
}
fn axis(raw: &RawValue) -> Result<Axis, DecodeError> {
    match string(raw)?.as_str() {
        "x" => Ok(Axis::X),
        "y" => Ok(Axis::Y),
        "z" => Ok(Axis::Z),
        _ => Err(DecodeError::Field("axis")),
    }
}
fn gradient_coordinate(raw: &RawValue) -> Result<GradientCoordinate, DecodeError> {
    if raw.get().starts_with('{') {
        let anchor = match VerticalAnchor::from_json(raw.get())? {
            VerticalAnchor::Absolute(v) => GradientAnchor::Absolute(v),
            VerticalAnchor::AboveBottom(v) => GradientAnchor::AboveBottom(v),
            VerticalAnchor::BelowTop(v) => GradientAnchor::BelowTop(v),
            VerticalAnchor::RelativeToSeaLevel(v) => GradientAnchor::RelativeToSeaLevel(v),
        };
        Ok(GradientCoordinate::YAnchor(anchor))
    } else {
        Ok(GradientCoordinate::Absolute(integer(raw)?))
    }
}
fn upscale_axis(raw: &RawValue) -> Result<UpscaleAxis, DecodeError> {
    let object: Object = serde_json::from_str(raw.get())?;
    let mode = match string(required(&object, "mode")?)?.as_str() {
        "nearest_neighbor" => UpscaleMode::NearestNeighbor,
        "interpolate_linear" => UpscaleMode::InterpolateLinear,
        "interpolate_cosine" => UpscaleMode::InterpolateCosine,
        "interpolate_cubic" => UpscaleMode::InterpolateCubic,
        "b_spline_cubic" => UpscaleMode::BSplineCubic,
        _ => return Err(DecodeError::Field("upscale mode")),
    };
    Ok(UpscaleAxis {
        mode,
        cell_size: int_range(required(&object, "cell_size")?, "cell_size", 1, 64)?,
    })
}

/// All entries are loaded atomically. Named child references resolve through
/// distinct registry holders; returned entry values are their direct graphs.
#[derive(Debug)]
pub struct DensityRegistry {
    graph: DensityGraph,
    values: BTreeMap<String, FunctionId>,     // LOOKUP
    noises: BTreeMap<String, NoiseId>,        // LOOKUP
    inline_noises: BTreeMap<String, NoiseId>, // LOOKUP
}
impl DensityRegistry {
    /// Input keys are registry identifiers, and values contain original JSON.
    /// This API accepts acyclic registries, at most 256 nested graph levels and
    /// at most 256 interval branches. A direct noise holder decodes like a registered one.
    pub fn from_json(
        noises: &BTreeMap<String, String>,    // LOOKUP
        densities: &BTreeMap<String, String>, // LOOKUP
    ) -> Result<Self, DecodeError> {
        let mut loader = Loader {
            graph: DensityGraph::new(),
            noises: BTreeMap::new(),
            inline_noises: BTreeMap::new(),
            definitions: BTreeMap::new(),
            values: BTreeMap::new(),
            active: BTreeSet::new(),
        };
        // ORDER-FREE: sorted keys
        for (name, json) in noises {
            let name = identifier(name)?;
            let noise = loader
                .graph
                .register_noise(name.clone(), decode_noise(json)?)?;
            loader.noises.insert(name, noise);
        }
        // ORDER-FREE: sorted keys
        for (name, json) in densities {
            let name = identifier(name)?;
            let raw: Box<RawValue> = serde_json::from_str(json)?;
            if loader.definitions.insert(name.clone(), raw).is_some() {
                return Err(DecodeError::Registry(format!(
                    "duplicate density identifier: {name}"
                )));
            }
        }
        let names: Vec<_> = loader.definitions.keys().cloned().collect(); // ORDER-FREE: sorted keys
        for name in names {
            loader.resolve(&name, 0)?;
        }
        Ok(Self {
            graph: loader.graph,
            values: loader.values,
            noises: loader.noises,
            inline_noises: loader.inline_noises,
        })
    }
    /// The noises that came as direct holders: vanilla's `createNoiseSampler` refuses them (`unwrapKey().orElseThrow()`), so a router that samples one must not build.
    pub fn inline_noises(&self) -> impl Iterator<Item = NoiseId> + '_ {
        self.inline_noises.values().copied() // ORDER-FREE: sorted keys
    }
    pub fn graph(&self) -> &DensityGraph {
        &self.graph
    }
    pub fn into_graph(self) -> DensityGraph {
        self.graph
    }
    pub fn entries(&self) -> impl Iterator<Item = (&str, FunctionId)> {
        self.values.iter().map(|(name, id)| (name.as_str(), *id)) // ORDER-FREE: sorted keys
    }
    pub fn value(&self, name: &str) -> Option<FunctionId> {
        self.values.get(name).copied()
    }
    pub fn reference(&self, name: &str) -> Option<FunctionId> {
        self.graph.function(name)
    }
    /// Decode direct roots against this registry, retaining shared named holders.
    /// All roots are added atomically; a failure leaves existing IDs and graphs
    /// intact. Roots are not registered as additional named density entries.
    pub fn decode_functions(&mut self, json: &[&str]) -> Result<Vec<FunctionId>, DecodeError> {
        let mut loader = Loader {
            graph: self.graph.clone(),
            noises: self.noises.clone(),
            inline_noises: self.inline_noises.clone(),
            definitions: BTreeMap::new(),
            values: BTreeMap::new(),
            active: BTreeSet::new(),
        };
        let roots = json
            .iter()
            .map(|json| {
                let raw: Box<RawValue> = serde_json::from_str(json)?;
                loader.decode(&raw, 0)
            })
            .collect::<Result<_, _>>()?;
        self.graph = loader.graph;
        self.inline_noises = loader.inline_noises;
        Ok(roots)
    }
}
struct Loader {
    graph: DensityGraph,
    noises: BTreeMap<String, NoiseId>,            // LOOKUP
    inline_noises: BTreeMap<String, NoiseId>,     // LOOKUP
    definitions: BTreeMap<String, Box<RawValue>>, // LOOKUP
    values: BTreeMap<String, FunctionId>,         // LOOKUP
    active: BTreeSet<String>,                     // LOOKUP
}
impl Loader {
    fn resolve(&mut self, name: &str, depth: usize) -> Result<FunctionId, DecodeError> {
        if let Some(id) = self.graph.function(name) {
            return Ok(id);
        }
        if depth > 256 {
            return Err(DecodeError::Field("density nesting"));
        }
        if !self.active.insert(name.to_owned()) {
            return Err(DecodeError::Registry(format!(
                "cyclic density reference: {name}"
            )));
        }
        let raw = self
            .definitions
            .get(name)
            .ok_or_else(|| DecodeError::Registry(format!("unknown density reference: {name}")))?
            .clone();
        let value = self.decode(&raw, depth + 1)?;
        let reference = self.graph.register_function(name.to_owned(), value)?;
        self.values.insert(name.to_owned(), value);
        self.active.remove(name);
        Ok(reference)
    }
    fn input(
        &mut self,
        object: &Object,
        name: &'static str,
        depth: usize,
    ) -> Result<FunctionId, DecodeError> {
        self.decode(required(object, name)?, depth + 1)
    }
    fn optional_input(
        &mut self,
        object: &Object,
        name: &'static str,
        fallback: f32,
        depth: usize,
    ) -> Result<FunctionId, DecodeError> {
        match optional(object, name) {
            Some(raw) => self.decode(raw, depth + 1),
            None => Ok(self.graph.insert(GraphNode::Constant(fallback))?),
        }
    }
    fn noise(&mut self, object: &Object) -> Result<NoiseId, DecodeError> {
        let raw = required(object, "noise")?;
        if raw.get().starts_with('{') {
            if let Some(id) = self.inline_noises.get(raw.get()) {
                return Ok(*id);
            }
            let name = format!("inline#{}", self.inline_noises.len());
            let id = self.graph.register_noise(name, decode_noise(raw.get())?)?;
            self.inline_noises.insert(raw.get().to_owned(), id);
            return Ok(id);
        }
        let name = identifier(&string(raw)?)?;
        self.noises
            .get(&name)
            .copied()
            .ok_or_else(|| DecodeError::Registry(format!("unknown noise reference: {name}")))
    }
    fn decode(&mut self, raw: &RawValue, depth: usize) -> Result<FunctionId, DecodeError> {
        if depth > 256 {
            return Err(DecodeError::Field("density nesting"));
        }
        if raw.get().starts_with('"') {
            return self.resolve(&identifier(&string(raw)?)?, depth);
        }
        if !raw.get().starts_with('{') {
            return Ok(self.graph.insert(GraphNode::Constant(noise_value(raw)?))?);
        }
        let object: Object = serde_json::from_str(raw.get())?;
        let kind = identifier(&string(required(&object, "type")?)?)?;
        let unary = match kind.as_str() {
            "minecraft:abs" => Some(GraphUnary::Abs),
            "minecraft:square" => Some(GraphUnary::Square),
            "minecraft:cube" => Some(GraphUnary::Cube),
            "minecraft:sqrt" => Some(GraphUnary::Sqrt),
            "minecraft:half_negative" => Some(GraphUnary::HalfNegative),
            "minecraft:quarter_negative" => Some(GraphUnary::QuarterNegative),
            "minecraft:reciprocal" => Some(GraphUnary::Reciprocal),
            "minecraft:negate" => Some(GraphUnary::Negate),
            "minecraft:squeeze" => Some(GraphUnary::Squeeze),
            "minecraft:log" => Some(GraphUnary::Log),
            "minecraft:sign" => Some(GraphUnary::Sign),
            _ => None,
        };
        let binary = match kind.as_str() {
            "minecraft:add" => Some(GraphBinary::Add),
            "minecraft:sub" => Some(GraphBinary::Subtract),
            "minecraft:mul" => Some(GraphBinary::Multiply),
            "minecraft:div" => Some(GraphBinary::Divide),
            "minecraft:min" => Some(GraphBinary::Minimum),
            "minecraft:max" => Some(GraphBinary::Maximum),
            _ => None,
        };
        let node = if let Some(kind) = unary {
            GraphNode::Unary {
                kind,
                input: self.input(&object, "input", depth)?,
            }
        } else if let Some(kind) = binary {
            GraphNode::Binary {
                kind,
                left: self.input(&object, "left", depth)?,
                right: self.input(&object, "right", depth)?,
            }
        } else {
            match kind.as_str() {
                "minecraft:constant" => {
                    GraphNode::Constant(noise_value(required(&object, "value")?)?)
                }
                "minecraft:blend_alpha" => GraphNode::WorldField(WorldField::BlendAlpha),
                "minecraft:blend_offset" => GraphNode::WorldField(WorldField::BlendOffset),
                "minecraft:beardifier" => GraphNode::WorldField(WorldField::Beardifier),
                "minecraft:end_outer_islands" => GraphNode::EndIslands,
                "minecraft:cache" => GraphNode::Cache(self.input(&object, "input", depth)?),
                "minecraft:blend_density" => {
                    GraphNode::BlendDensity(self.input(&object, "input", depth)?)
                }
                "minecraft:pow" => GraphNode::Power {
                    base: self.input(&object, "base", depth)?,
                    exponent: self.input(&object, "exponent", depth)?,
                },
                "minecraft:floor" | "minecraft:round" | "minecraft:ceil" | "minecraft:truncate" => {
                    GraphNode::Round {
                        mode: match kind.as_str() {
                            "minecraft:floor" => RoundMode::Floor,
                            "minecraft:round" => RoundMode::Round,
                            "minecraft:ceil" => RoundMode::Ceil,
                            _ => RoundMode::Truncate,
                        },
                        input: self.input(&object, "input", depth)?,
                        multiple: self.optional_input(&object, "multiple", 1.0, depth)?,
                    }
                }
                "minecraft:gradient" => {
                    let axis = axis(required(&object, "axis")?)?;
                    let from = gradient_coordinate(required(&object, "from_coordinate")?)?;
                    let to = gradient_coordinate(required(&object, "to_coordinate")?)?;
                    if from == to {
                        return Err(DecodeError::Field("gradient coordinates"));
                    }
                    let tiling = match optional(&object, "tiling")
                        .map(string)
                        .transpose()?
                        .as_deref()
                        .unwrap_or("clamp_to_edge")
                    {
                        "clamp_to_edge" => TilingMode::ClampToEdge,
                        "repeat" => TilingMode::Repeat,
                        "mirrored_repeat" => TilingMode::MirroredRepeat,
                        _ => return Err(DecodeError::Field("tiling")),
                    };
                    let low = noise_value(required(&object, "from_value")?)?;
                    let high = noise_value(required(&object, "to_value")?)?;
                    match (from, to) {
                        (GradientCoordinate::Absolute(from), GradientCoordinate::Absolute(to)) => {
                            GraphNode::Gradient {
                                axis,
                                tiling,
                                from,
                                to,
                                low,
                                high,
                            }
                        }
                        _ if axis != Axis::Y => {
                            return Err(DecodeError::Field("gradient vertical anchor"));
                        }
                        (from, to) => GraphNode::AnchoredGradient {
                            tiling,
                            from,
                            to,
                            low,
                            high,
                        },
                    }
                }
                "minecraft:domain_warp" => {
                    let input = self.input(&object, "input", depth)?;
                    let offset_x = self.optional_input(&object, "offset_x", 0.0, depth)?;
                    let offset_y = self.optional_input(&object, "offset_y", 0.0, depth)?;
                    let offset_z = self.optional_input(&object, "offset_z", 0.0, depth)?;
                    if self.graph.is_literal_zero(offset_x)
                        && self.graph.is_literal_zero(offset_y)
                        && self.graph.is_literal_zero(offset_z)
                    {
                        return Err(DecodeError::Field("domain_warp offsets"));
                    }
                    GraphNode::DomainWarp {
                        input,
                        offset_x,
                        offset_y,
                        offset_z,
                    }
                }
                "minecraft:noise" => GraphNode::Noise {
                    noise: self.noise(&object)?,
                    xz_scale: double(required(&object, "xz_scale")?)?,
                    y_scale: double(required(&object, "y_scale")?)?,
                    shift_x: self.optional_input(&object, "shift_x", 0.0, depth)?,
                    shift_y: self.optional_input(&object, "shift_y", 0.0, depth)?,
                    shift_z: self.optional_input(&object, "shift_z", 0.0, depth)?,
                },
                "minecraft:shift" | "minecraft:shift_a" | "minecraft:shift_b" => {
                    GraphNode::OffsetNoise {
                        noise: self.noise(&object)?,
                        kind: match kind.as_str() {
                            "minecraft:shift" => ShiftNoiseKind::Shift,
                            "minecraft:shift_a" => ShiftNoiseKind::ShiftA,
                            _ => ShiftNoiseKind::ShiftB,
                        },
                    }
                }
                "minecraft:old_blended_noise" => GraphNode::BlendedNoise(BlendedNoise {
                    xz_scale: double_range(
                        required(&object, "xz_scale")?,
                        "xz_scale",
                        0.001,
                        1000.0,
                    )?,
                    y_scale: double_range(required(&object, "y_scale")?, "y_scale", 0.001, 1000.0)?,
                    xz_factor: double_range(
                        required(&object, "xz_factor")?,
                        "xz_factor",
                        0.001,
                        1000.0,
                    )?,
                    y_factor: double_range(
                        required(&object, "y_factor")?,
                        "y_factor",
                        0.001,
                        1000.0,
                    )?,
                    smear_scale_multiplier: double_range(
                        required(&object, "smear_scale_multiplier")?,
                        "smear_scale_multiplier",
                        1.0,
                        8.0,
                    )?,
                }),
                "minecraft:slice" => GraphNode::Slice {
                    axis: axis(required(&object, "axis")?)?,
                    coordinate: integer(required(&object, "coordinate")?)?,
                    input: self.input(&object, "input", depth)?,
                },
                "minecraft:interpolated" => GraphNode::Interpolated {
                    input: self.input(&object, "input", depth)?,
                    xz: int_range(
                        required(&object, "cell_size_xz")?,
                        "cell_size_xz",
                        1,
                        i32::MAX,
                    )?,
                    y: int_range(
                        required(&object, "cell_size_y")?,
                        "cell_size_y",
                        1,
                        i32::MAX,
                    )?,
                },
                "minecraft:upscale" => GraphNode::Upscale {
                    input: self.input(&object, "input", depth)?,
                    axes: [
                        upscale_axis(required(&object, "x")?)?,
                        upscale_axis(required(&object, "y")?)?,
                        upscale_axis(required(&object, "z")?)?,
                    ],
                },
                "minecraft:find_top_surface" => GraphNode::Surface {
                    density: self.input(&object, "density", depth)?,
                    upper: self.input(&object, "upper_bound", depth)?,
                    lower: int_range(
                        required(&object, "lower_bound")?,
                        "lower_bound",
                        -4064,
                        4062,
                    )?,
                    height: int_range(
                        required(&object, "cell_height")?,
                        "cell_height",
                        1,
                        i32::MAX,
                    )?,
                },
                "minecraft:clamp" => {
                    let min = noise_value(required(&object, "min")?)?;
                    let max = noise_value(required(&object, "max")?)?;
                    if max < min {
                        return Err(DecodeError::Field("clamp bounds"));
                    }
                    GraphNode::Clamp {
                        input: self.input(&object, "input", depth)?,
                        min,
                        max,
                    }
                }
                "minecraft:range_choice" => GraphNode::Choice {
                    input: self.input(&object, "input", depth)?,
                    min: noise_value(required(&object, "min_inclusive")?)?,
                    max: noise_value(required(&object, "max_exclusive")?)?,
                    inside: self.input(&object, "when_in_range", depth)?,
                    outside: self.input(&object, "when_out_of_range", depth)?,
                },
                "minecraft:lerp" => GraphNode::Lerp {
                    alpha: self.input(&object, "alpha", depth)?,
                    first: self.input(&object, "first", depth)?,
                    second: self.input(&object, "second", depth)?,
                },
                "minecraft:interval_select" => {
                    let thresholds: Vec<Box<RawValue>> =
                        serde_json::from_str(required(&object, "thresholds")?.get())?;
                    let thresholds: Vec<f32> = thresholds
                        .iter()
                        .map(|raw| noise_value(raw))
                        .collect::<Result<_, _>>()?;
                    let functions: Vec<Box<RawValue>> =
                        serde_json::from_str(required(&object, "functions")?.get())?;
                    if functions.len() < 2
                        || functions.len() > 256
                        || functions.len() != thresholds.len() + 1
                        || thresholds
                            .windows(2)
                            .any(|pair| pair[0].total_cmp(&pair[1]).is_gt())
                    {
                        return Err(DecodeError::Field("interval selection"));
                    }
                    let input = self.input(&object, "input", depth)?;
                    let branches = functions
                        .iter()
                        .map(|raw| self.decode(raw, depth + 1))
                        .collect::<Result<_, _>>()?;
                    GraphNode::IntervalSelect {
                        input,
                        thresholds: Arc::from(thresholds),
                        branches,
                    }
                }
                "minecraft:distance_to_point" => {
                    let raw: Vec<Box<RawValue>> =
                        serde_json::from_str(required(&object, "point")?.get())?;
                    if raw.len() != 3 {
                        return Err(DecodeError::Field("point"));
                    }
                    let point = [integer(&raw[0])?, integer(&raw[1])?, integer(&raw[2])?];
                    let metric = match string(required(&object, "metric")?)?.as_str() {
                        "euclidean" => DistanceMetric::Euclidean,
                        "euclidean_squared" => DistanceMetric::EuclideanSquared,
                        "manhattan" => DistanceMetric::Manhattan,
                        "chebyshev" => DistanceMetric::Chebyshev,
                        _ => return Err(DecodeError::Field("metric")),
                    };
                    GraphNode::DistanceToPoint { point, metric }
                }
                "minecraft:spline" => {
                    GraphNode::Spline(self.spline(required(&object, "spline")?, depth + 1)?)
                }
                _ => {
                    return Err(DecodeError::Registry(format!(
                        "unknown density type: {kind}"
                    )));
                }
            }
        };
        Ok(self.graph.insert(node)?)
    }
    fn spline(
        &mut self,
        raw: &RawValue,
        depth: usize,
    ) -> Result<CubicSpline<FunctionId>, DecodeError> {
        if depth > 256 {
            return Err(DecodeError::Field("spline nesting"));
        }
        if !raw.get().starts_with('{') {
            return Ok(CubicSpline::Constant(float(raw)?));
        }
        let object: Object = serde_json::from_str(raw.get())?;
        let coordinate = self.input(&object, "coordinate", depth)?;
        let points: Vec<Box<RawValue>> = serde_json::from_str(required(&object, "points")?.get())?;
        let points = points
            .iter()
            .map(|raw| {
                let point: Object = serde_json::from_str(raw.get())?;
                Ok(SplinePoint {
                    location: float(required(&point, "location")?)?,
                    derivative: float(required(&point, "derivative")?)?,
                    value: self.spline(required(&point, "value")?, depth + 1)?,
                })
            })
            .collect::<Result<_, DecodeError>>()?;
        CubicSpline::multipoint(coordinate, points)
            .map_err(|error| DecodeError::Graph(error.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sunrise_core::density::{SamplerContext, graph::DensityCompiler};
    #[test]
    fn numeric_tokens_keep_negative_zero_and_avoid_double_rounding() {
        let densities = BTreeMap::from([
            ("minecraft:negative_zero".into(), "-0".into()),
            (
                "minecraft:rounded".into(),
                "1.0000000596046447753906250000000001".into(),
            ),
        ]);
        let registry = DensityRegistry::from_json(&BTreeMap::new(), &densities).unwrap();
        let zero = registry.value("minecraft:negative_zero").unwrap();
        let rounded = registry.value("minecraft:rounded").unwrap();
        let compiler = DensityCompiler::new(registry.into_graph());
        let mut context = SamplerContext::default();
        assert_eq!(
            compiler
                .compile_raw(zero)
                .unwrap()
                .sample_value(&mut context, [0; 3])
                .unwrap()
                .to_bits(),
            0x8000_0000
        );
        assert_eq!(
            compiler
                .compile_raw(rounded)
                .unwrap()
                .sample_value(&mut context, [0; 3])
                .unwrap()
                .to_bits(),
            0x3f80_0001
        );
    }
    #[test]
    fn forward_references_share_named_holders_and_reject_cycles_or_missing_values() {
        let mut densities = BTreeMap::from([
            (
                "minecraft:a".into(),
                r#"{"type":"add","left":"z","right":"minecraft:z"}"#.into(),
            ),
            ("minecraft:z".into(), "0.5".into()),
        ]);
        let registry = DensityRegistry::from_json(&BTreeMap::new(), &densities).unwrap();
        let root = registry.value("minecraft:a").unwrap();
        let compiler = DensityCompiler::new(registry.into_graph());
        assert_eq!(
            compiler
                .compile_raw(root)
                .unwrap()
                .sample_value(&mut SamplerContext::default(), [0; 3])
                .unwrap(),
            1.0
        );
        densities.insert("minecraft:z".into(), r#""a""#.into());
        assert!(DensityRegistry::from_json(&BTreeMap::new(), &densities).is_err());
        densities.remove("minecraft:z");
        assert!(DensityRegistry::from_json(&BTreeMap::new(), &densities).is_err());
    }
    #[test]
    fn codec_validation_rejects_invalid_gradients_intervals_and_splines() {
        for json in [
            r#"{"type":"gradient","axis":"y","from_coordinate":0,"to_coordinate":0,"from_value":0,"to_value":1}"#,
            r#"{"type":"interval_select","input":0,"thresholds":[0,-0],"functions":[0,1,2]}"#,
            r#"{"type":"interpolated","input":0,"cell_size_xz":0,"cell_size_y":8}"#,
            r#"{"type":"spline","spline":{"coordinate":0,"points":[]}}"#,
            r#"{"type":"clamp","input":0,"min":1,"max":-1}"#,
        ] {
            assert!(
                DensityRegistry::from_json(
                    &BTreeMap::new(),
                    &BTreeMap::from([("minecraft:a".into(), json.into())])
                )
                .is_err(),
                "{json}"
            );
        }
    }

    #[test]
    fn codec_decodes_all_26_4_upscale_modes_and_rejects_invalid_axes() {
        let valid = r#"{"type":"minecraft:upscale","input":1,"x":{"mode":"nearest_neighbor","cell_size":1},"y":{"mode":"interpolate_linear","cell_size":8},"z":{"mode":"interpolate_cosine","cell_size":16}}"#;
        let registry = DensityRegistry::from_json(
            &BTreeMap::new(),
            &BTreeMap::from([("minecraft:a".into(), valid.into())]),
        )
        .unwrap();
        let root = registry.value("minecraft:a").unwrap();
        let compiler = DensityCompiler::new(registry.into_graph());
        assert_eq!(
            compiler
                .compile_raw(root)
                .unwrap()
                .sample_value(&mut SamplerContext::default(), [3, 5, 7])
                .unwrap(),
            1.0
        );

        for mode in ["interpolate_cubic", "b_spline_cubic"] {
            let json = format!(
                r#"{{"type":"minecraft:upscale","input":1,"x":{{"mode":"{mode}","cell_size":64}},"y":{{"mode":"nearest_neighbor","cell_size":1}},"z":{{"mode":"nearest_neighbor","cell_size":1}}}}"#
            );
            assert!(
                DensityRegistry::from_json(
                    &BTreeMap::new(),
                    &BTreeMap::from([("minecraft:a".into(), json)])
                )
                .is_ok()
            );
        }

        for axis in [
            r#""x":{"mode":"unrecognized","cell_size":1}"#,
            r#""x":{"mode":"nearest_neighbor","cell_size":0}"#,
            r#""x":{"mode":"nearest_neighbor","cell_size":65}"#,
        ] {
            let json = format!(
                r#"{{"type":"minecraft:upscale","input":1,{axis},"y":{{"mode":"nearest_neighbor","cell_size":1}},"z":{{"mode":"nearest_neighbor","cell_size":1}}}}"#
            );
            assert!(
                DensityRegistry::from_json(
                    &BTreeMap::new(),
                    &BTreeMap::from([("minecraft:a".into(), json)])
                )
                .is_err()
            );
        }
    }

    #[test]
    fn gradient_accepts_vertical_anchors_only_on_y_axis_and_resolves_per_world_height() {
        use sunrise_core::density::graph::{CompileError, VerticalAnchorContext};

        // Anchors on X or Z axes (even {"absolute": 0}) must be rejected.
        for bad in [
            r#"{"type":"gradient","axis":"x","from_coordinate":{"above_bottom":0},"to_coordinate":16,"from_value":0,"to_value":1}"#,
            r#"{"type":"gradient","axis":"z","from_coordinate":0,"to_coordinate":{"below_top":0},"from_value":0,"to_value":1}"#,
            r#"{"type":"gradient","axis":"x","from_coordinate":{"absolute":0},"to_coordinate":16,"from_value":0,"to_value":1}"#,
            r#"{"type":"gradient","axis":"y","from_coordinate":{"above_bottom":8},"to_coordinate":{"above_bottom":8},"from_value":0,"to_value":1}"#,
        ] {
            assert!(
                DensityRegistry::from_json(
                    &BTreeMap::new(),
                    &BTreeMap::from([("minecraft:g".into(), bad.into())])
                )
                .is_err(),
                "{bad}"
            );
        }

        // Y-axis gradient mixing above_bottom and below_top anchors.
        let json = r#"{"type":"gradient","axis":"y","from_coordinate":{"above_bottom":0},"to_coordinate":{"below_top":0},"from_value":0,"to_value":1}"#;
        let registry = DensityRegistry::from_json(
            &BTreeMap::new(),
            &BTreeMap::from([("minecraft:g".into(), json.into())]),
        )
        .unwrap();
        let root = registry.value("minecraft:g").unwrap();
        let graph = registry.into_graph();

        // Compiling without vertical anchors must fail explicitly.
        assert_eq!(
            DensityCompiler::new(graph.clone())
                .compile_raw(root)
                .unwrap_err(),
            CompileError::MissingVerticalAnchors
        );

        // Tall world: min_y = -64, height = 384 -> max_y = 319.
        let tall = DensityCompiler::new(graph.clone())
            .with_vertical_anchors(VerticalAnchorContext::new(-64, 384, 63))
            .compile_raw(root)
            .unwrap();
        let mut ctx = SamplerContext::default();
        assert_eq!(tall.sample_value(&mut ctx, [0, -64, 0]).unwrap(), 0.0);
        assert_eq!(tall.sample_value(&mut ctx, [0, 319, 0]).unwrap(), 1.0);
        assert!(tall.sample_value(&mut ctx, [0, 0, 0]).unwrap() > 0.0);

        // Short world: min_y = 0, height = 128 -> max_y = 127.
        let short = DensityCompiler::new(graph)
            .with_vertical_anchors(VerticalAnchorContext::new(0, 128, 63))
            .compile_raw(root)
            .unwrap();
        assert_eq!(short.sample_value(&mut ctx, [0, 0, 0]).unwrap(), 0.0);
        assert_eq!(short.sample_value(&mut ctx, [0, 127, 0]).unwrap(), 1.0);

        // Anchors resolving to the same Y coordinate clamp to [from, from + 1].
        let equal_resolved = r#"{"type":"gradient","axis":"y","from_coordinate":{"above_bottom":0},"to_coordinate":{"below_top":127},"from_value":2,"to_value":6}"#;
        let eq_reg = DensityRegistry::from_json(
            &BTreeMap::new(),
            &BTreeMap::from([("minecraft:g".into(), equal_resolved.into())]),
        )
        .unwrap();
        let eq_root = eq_reg.value("minecraft:g").unwrap();
        let eq_sampler = DensityCompiler::new(eq_reg.into_graph())
            .with_vertical_anchors(VerticalAnchorContext::new(0, 128, 63))
            .compile_raw(eq_root)
            .unwrap();
        assert_eq!(eq_sampler.sample_value(&mut ctx, [0, 0, 0]).unwrap(), 2.0);
        assert_eq!(eq_sampler.sample_value(&mut ctx, [0, 1, 0]).unwrap(), 6.0);
    }

    #[test]
    fn domain_warp_validates_offsets_and_truncates_toward_zero() {
        // Reject all offsets missing or explicitly 0.
        for bad in [
            r#"{"type":"domain_warp","input":1}"#,
            r#"{"type":"domain_warp","input":1,"offset_x":0}"#,
            r#"{"type":"domain_warp","input":1,"offset_x":0,"offset_y":0,"offset_z":0}"#,
            r#"{"type":"domain_warp","input":1,"offset_y":{"type":"constant","value":0.0}}"#,
        ] {
            assert!(
                DensityRegistry::from_json(
                    &BTreeMap::new(),
                    &BTreeMap::from([("minecraft:w".into(), bad.into())])
                )
                .is_err(),
                "{bad}"
            );
        }

        // Signed fractional constant offsets truncate toward zero: +1.9 -> +1, -1.9 -> -1, -0.9 -> 0.
        let densities = BTreeMap::from([
            (
                "minecraft:gx".into(),
                r#"{"type":"gradient","axis":"x","from_coordinate":-100,"to_coordinate":100,"from_value":-100,"to_value":100}"#.into(),
            ),
            (
                "minecraft:gy".into(),
                r#"{"type":"gradient","axis":"y","from_coordinate":-100,"to_coordinate":100,"from_value":-100,"to_value":100}"#.into(),
            ),
            (
                "minecraft:gz".into(),
                r#"{"type":"gradient","axis":"z","from_coordinate":-100,"to_coordinate":100,"from_value":-100,"to_value":100}"#.into(),
            ),
            (
                "minecraft:w_pos".into(),
                r#"{"type":"domain_warp","input":"minecraft:gx","offset_x":1.9}"#.into(),
            ),
            (
                "minecraft:w_neg".into(),
                r#"{"type":"domain_warp","input":"minecraft:gy","offset_y":-1.9}"#.into(),
            ),
            (
                "minecraft:w_small_neg".into(),
                r#"{"type":"domain_warp","input":"minecraft:gz","offset_z":-0.9}"#.into(),
            ),
        ]);
        let registry = DensityRegistry::from_json(&BTreeMap::new(), &densities).unwrap();
        let w_pos = registry.value("minecraft:w_pos").unwrap();
        let w_neg = registry.value("minecraft:w_neg").unwrap();
        let w_small_neg = registry.value("minecraft:w_small_neg").unwrap();
        let mut compiler = DensityCompiler::new(registry.into_graph());
        let mut ctx = SamplerContext::default();
        assert_eq!(
            compiler
                .get_sampler(w_pos)
                .unwrap()
                .sample_value(&mut ctx, [10, 5, 3])
                .unwrap(),
            11.0
        );
        assert_eq!(
            compiler
                .get_sampler(w_neg)
                .unwrap()
                .sample_value(&mut ctx, [10, 5, 3])
                .unwrap(),
            4.0
        );
        assert_eq!(
            compiler
                .get_sampler(w_small_neg)
                .unwrap()
                .sample_value(&mut ctx, [10, 5, 3])
                .unwrap(),
            3.0
        );
    }
}
