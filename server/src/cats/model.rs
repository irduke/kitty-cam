//! Finds cats with a model from an ONNX file, on one processor core. What such a file must hold is
//! in `docs/models.md`.

use std::{
    error::Error,
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::Arc,
};

use tract_onnx::{pb::ModelProto, prelude::*};

use super::{Cat, Detector, PictureSize, Sighting, Thresholds};

const BUILT_IN: &[u8] = include_bytes!("../../assets/yolox-nano-416x234.onnx");
/// For each box: left, top, right, bottom and the score.
const NUMBERS: usize = 5;
/// Of two boxes that overlap more than this, only the likelier one is kept.
const MOST_OVERLAP: f32 = 0.45;
/// The longest side of a picture, in pixels. More would only be a mistake.
const LONGEST_SIDE: usize = 4096;

pub struct Model {
    runnable: Arc<TypedRunnableModel>,
    size: PictureSize,
    thresholds: Thresholds,
}

impl Model {
    /// Prepares the model that is part of the program, which takes a moment.
    pub fn built_in() -> Result<Self, Box<dyn Error>> {
        Self::from_bytes(BUILT_IN)
    }

    /// Prepares the model in a file, and tries it on an empty picture.
    pub fn from_file(path: &Path) -> Result<Self, Box<dyn Error>> {
        let bytes = fs::read(path)?;
        // A model that `tract` does not expect can make it panic.
        catch_unwind(AssertUnwindSafe(|| Self::from_bytes(&bytes)))
            .unwrap_or_else(|_| Err("the model makes tract crash".into()))
    }

    fn from_bytes(mut bytes: &[u8]) -> Result<Self, Box<dyn Error>> {
        let proto = tract_onnx::onnx()
            .proto_model_for_read(&mut bytes)
            .map_err(with_causes)?;
        Self::from_proto(&proto)
    }

    fn from_proto(proto: &ModelProto) -> Result<Self, Box<dyn Error>> {
        let thresholds = thresholds(proto)?;
        let model = tract_onnx::onnx()
            .model_for_proto_model(proto)
            .map_err(with_causes)?;
        let size = picture_size(&model)?;
        let runnable = model
            .into_optimized()
            .and_then(IntoRunnable::into_runnable)
            .map_err(with_causes)?;
        let model = Self {
            runnable,
            size,
            thresholds,
        };
        model.run(&vec![0; size.bytes()])?;
        Ok(model)
    }

    /// The model's numbers, `NUMBERS` for each box.
    fn run(&self, picture: &[u8]) -> Result<Vec<f32>, Box<dyn Error>> {
        let shape = [1, self.size.height, self.size.width, 3];
        let input = Tensor::from_shape(&shape, picture).map_err(with_causes)?;
        let outputs = self.runnable.run(tvec!(input.into()));
        let outputs = outputs.map_err(with_causes)?;
        let output = outputs.first().ok_or("the model gives nothing")?;
        if !matches!(output.shape(), [1, _, NUMBERS]) {
            let shape = output.shape();
            return Err(format!("the model gives {shape:?} numbers and not [1, N, 5]").into());
        }
        let numbers = output.to_plain_array_view::<f32>().map_err(with_causes)?;
        Ok(numbers.iter().copied().collect())
    }
}

impl Detector for Model {
    fn picture_size(&self) -> PictureSize {
        self.size
    }

    fn thresholds(&self) -> Thresholds {
        self.thresholds
    }

    fn sightings(&mut self, picture: &[u8]) -> Result<Vec<Sighting>, Box<dyn Error>> {
        Ok(sightings(&self.run(picture)?, self.thresholds.stays_at))
    }
}

/// By itself, an error of `tract` only says what it was doing, and not what went wrong.
fn with_causes(error: TractError) -> Box<dyn Error> {
    format!("{error:#}").into()
}

/// The size of the pictures that the model takes.
fn picture_size(model: &InferenceModel) -> Result<PictureSize, Box<dyn Error>> {
    let input = model.input_fact(0).map_err(with_causes)?;
    let shape = input.shape.as_concrete_finite().map_err(with_causes)?;
    let size = match shape.as_deref() {
        Some(&[1, height, width, 3]) if input.datum_type == u8::datum_type().into() => {
            PictureSize { width, height }
        }
        _ => {
            let wanted = "one picture of whole numbers from 0 to 255, [1, height, width, 3]";
            return Err(format!("the model takes {input:?} and not {wanted}").into());
        }
    };
    let sides = 1..=LONGEST_SIDE;
    // GStreamer fills up the rows of any other width.
    if !sides.contains(&size.width) || !sides.contains(&size.height) || size.width % 4 != 0 {
        let PictureSize { width, height } = size;
        return Err(format!(
            "the model takes pictures of {width}x{height}, but the width must be a multiple of 4, \
             and neither side more than {LONGEST_SIDE}"
        )
        .into());
    }
    Ok(size)
}

/// The limits in the model's metadata.
fn thresholds(proto: &ModelProto) -> Result<Thresholds, String> {
    let read = |key: &str| {
        let entry = proto.metadata_props.iter().find(|entry| entry.key == key);
        let value = entry.ok_or_else(|| format!("the model's metadata has no {key}"))?;
        let value = &value.value;
        let number = value.parse().ok().filter(|n| *n > 0.0 && *n <= 1.0);
        number
            .ok_or_else(|| format!("{key} in the model's metadata is {value:?}, not above 0 to 1"))
    };
    let thresholds = Thresholds {
        appears_at: read("appears_at")?,
        appears_at_when_turned: read("appears_at_when_turned")?,
        stays_at: read("stays_at")?,
    };
    let lowest = thresholds.appears_at.min(thresholds.appears_at_when_turned);
    if thresholds.stays_at > lowest {
        return Err("stays_at in the model's metadata is above a limit to appear".to_owned());
    }
    Ok(thresholds)
}

/// Reads the model's numbers. Each cat is there once, and only if its score is at least `lowest`.
fn sightings(numbers: &[f32], lowest: f32) -> Vec<Sighting> {
    let (boxes, _) = numbers.as_chunks::<NUMBERS>();
    let found = boxes
        .iter()
        .filter_map(|&[left, top, right, bottom, score]| {
            if score.is_nan() || score < lowest {
                return None;
            }
            let [left, top, right, bottom] =
                [left, top, right, bottom].map(|side| side.clamp(0.0, 1.0));
            let cat = Cat {
                x: left,
                y: top,
                width: right - left,
                height: bottom - top,
            };
            (cat.width > 0.0 && cat.height > 0.0).then_some(Sighting { cat, score })
        });
    without_repeats(found.collect())
}

/// A model may see the same cat several times. Keeps the likeliest box of each, likeliest first.
fn without_repeats(mut found: Vec<Sighting>) -> Vec<Sighting> {
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Sighting> = vec![];
    for sighting in found {
        let is_new = |better: &Sighting| better.cat.overlap(&sighting.cat) <= MOST_OVERLAP;
        if kept.iter().all(is_new) {
            kept.push(sighting);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use tract_onnx::pb::{tensor_shape_proto::dimension::Value, type_proto};

    use super::*;

    /// Left, top, right and bottom in hundredths, and the score.
    fn found(numbers: &[[f32; 5]]) -> Vec<([i32; 4], f32)> {
        let hundredths = |share: f32| (share * 100.0).round() as i32;
        let found = sightings(numbers.as_flattened(), 0.1);
        let corners = found.iter().map(|Sighting { cat, score }| {
            let corners = [cat.x, cat.y, cat.x + cat.width, cat.y + cat.height];
            (corners.map(hundredths), *score)
        });
        corners.collect()
    }

    #[test]
    fn leaves_out_very_unlikely_cats_and_scores_that_are_not_numbers() {
        let scored = |score| [0.1, 0.2, 0.3, 0.5, score];
        assert_eq!(found(&[scored(0.09), scored(f32::NAN)]), []);
        let faint = found(&[scored(0.1)]);
        assert_eq!(
            faint,
            [([10, 20, 30, 50], 0.1)],
            "it may be on show already"
        );
    }

    #[test]
    fn a_cat_that_is_seen_several_times_is_there_once() {
        // They share 20 of 30 hundredths across, and then 15 of 35.
        let worse = [0.1, 0.1, 0.35, 0.5, 0.6];
        let close = [0.15, 0.1, 0.4, 0.5, 0.8];
        let apart = [0.2, 0.1, 0.45, 0.5, 0.8];
        assert_eq!(found(&[worse, close]), [([15, 10, 40, 50], 0.8)]);
        let both = [([20, 10, 45, 50], 0.8), ([10, 10, 35, 50], 0.6)];
        assert_eq!(found(&[worse, apart]), both, "the likelier one first");
    }

    #[test]
    fn boxes_end_where_the_picture_does() {
        let over_the_edge = [-0.1, 0.9, 0.2, 1.3, 0.9];
        assert_eq!(found(&[over_the_edge]), [([0, 90, 20, 100], 0.9)]);
        let outside = [0.2, 1.0, 0.4, 1.1, 0.9];
        let inside_out = [0.4, 0.4, 0.2, 0.2, 0.9];
        let nowhere = [f32::NAN, 0.1, 0.2, 0.2, 0.9];
        assert_eq!(found(&[outside, inside_out, nowhere]), []);
    }

    /// We made it from the published one ourselves.
    #[test]
    fn the_model_that_is_built_in_keeps_to_the_format() {
        let model = Model::built_in().unwrap();
        let size = PictureSize {
            width: 416,
            height: 234,
        };
        assert_eq!(model.picture_size(), size);
        let thresholds = Thresholds {
            appears_at: 0.3,
            appears_at_when_turned: 0.5,
            stays_at: 0.1,
        };
        assert_eq!(model.thresholds(), thresholds);
    }

    /// What is wrong with the model that is built in, after this change to it.
    fn complaint(change: impl FnOnce(&mut ModelProto)) -> String {
        let onnx = tract_onnx::onnx();
        let mut proto = onnx.proto_model_for_read(&mut &*BUILT_IN).unwrap();
        change(&mut proto);
        let refused = Model::from_proto(&proto).err();
        refused.expect("it is refused").to_string()
    }

    #[test]
    fn a_model_without_usable_limits_is_refused() {
        let text = complaint(|proto| proto.metadata_props.retain(|entry| entry.key != "stays_at"));
        assert!(text.contains("no stays_at"), "{text}");
        for (key, value) in [
            ("appears_at", "likely"),
            ("appears_at", "NaN"),
            ("appears_at_when_turned", "1.5"),
            ("stays_at", "0"),
            ("stays_at", "0.4"),
        ] {
            let text = complaint(|proto| {
                let mut entries = proto.metadata_props.iter_mut();
                entries.find(|entry| entry.key == key).unwrap().value = value.to_owned();
            });
            assert!(text.contains(key), "{key} {value}: {text}");
        }
    }

    /// Changes the size of the pictures that the model says it takes.
    fn set_side(proto: &mut ModelProto, side: usize, length: i64) {
        let input = &mut proto.graph.as_mut().unwrap().input[0];
        let Some(type_proto::Value::TensorType(tensor)) =
            input.r#type.as_mut().and_then(|kind| kind.value.as_mut())
        else {
            panic!("the input is a tensor");
        };
        tensor.shape.as_mut().unwrap().dim[side].value = Some(Value::DimValue(length));
    }

    #[test]
    fn a_model_for_pictures_that_the_camera_cannot_give_is_refused() {
        let text = complaint(|proto| set_side(proto, 3, 1));
        assert!(text.contains("[1, height, width, 3]"), "{text}");
        for (side, length) in [(1, 5000), (2, 5000), (2, 414)] {
            let text = complaint(|proto| set_side(proto, side, length));
            assert!(text.contains("multiple of 4"), "{side} {length}: {text}");
        }
    }

    #[test]
    fn a_model_with_another_kind_of_output_is_refused() {
        let text = complaint(|proto| {
            let graph = proto.graph.as_mut().unwrap();
            // The picture itself, as decimals.
            let planes = graph.node[0].output[0].clone();
            graph.output[0].name = planes;
            graph.output[0].r#type = None;
        });
        assert!(text.contains("not [1, N, 5]"), "{text}");
    }
}
