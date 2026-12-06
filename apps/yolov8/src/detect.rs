#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detection {
    pub class_id: usize,
    pub score: f32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Detection {
    pub fn csv(self) -> String {
        format!(
            "{},{:.6},{},{},{},{}",
            self.class_id, self.score, self.x, self.y, self.width, self.height
        )
    }

    fn iou(self, other: Self) -> f32 {
        let left = i64::from(self.x.max(other.x));
        let top = i64::from(self.y.max(other.y));
        let right = (i64::from(self.x) + i64::from(self.width))
            .min(i64::from(other.x) + i64::from(other.width));
        let bottom = (i64::from(self.y) + i64::from(self.height))
            .min(i64::from(other.y) + i64::from(other.height));
        let intersection = (right - left).max(0) * (bottom - top).max(0);
        let union = i64::from(self.width) * i64::from(self.height)
            + i64::from(other.width) * i64::from(other.height)
            - intersection;
        intersection as f32 / union as f32
    }
}

pub struct Settings {
    model: (usize, usize),
    frame: (usize, usize),
    classes: usize,
    confidence: f32,
    iou: f32,
}

impl Settings {
    pub fn new(
        model: (usize, usize),
        frame: (usize, usize),
        classes: usize,
        confidence: f32,
        iou: f32,
    ) -> Result<Self, &'static str> {
        if [model.0, model.1, frame.0, frame.1, classes]
            .iter()
            .any(|value| !(1..=8192).contains(value))
            || !(0.0..=1.0).contains(&confidence)
            || !(0.0..=1.0).contains(&iou)
        {
            return Err("invalid dimensions, class count, or thresholds");
        }
        Ok(Self {
            model,
            frame,
            classes,
            confidence,
            iou,
        })
    }

    // The SDK detection model produces [1, 4 + classes, candidates].
    // Scores are already activated. The SDK resizes without letterboxing.
    pub fn decode(&self, data: &[f32]) -> Result<Vec<Detection>, &'static str> {
        let channels = 4 + self.classes;
        let count = data.len() / channels;
        if count == 0 || count > 25_200 || count * channels != data.len() {
            return Err("unexpected YOLOv8 output tensor length");
        }
        let sx = self.frame.0 as f32 / self.model.0 as f32;
        let sy = self.frame.1 as f32 / self.model.1 as f32;
        let mut candidates = Vec::new();
        for index in 0..count {
            let at = |channel| data[channel * count + index];
            let mut best = (0, self.confidence);
            for class in 0..self.classes {
                let score = at(class + 4);
                if score.is_finite() && score > best.1 {
                    best = (class, score);
                }
            }
            if best.1 <= self.confidence {
                continue;
            }
            let [cx, cy, w, h] = [at(0), at(1), at(2), at(3)];
            if ![cx, cy, w, h].iter().all(|value| value.is_finite()) || w <= 0.0 || h <= 0.0 {
                continue;
            }
            // Preserve the SDK's integer box representation before global NMS.
            let width = (w * sx) as i32;
            let height = (h * sy) as i32;
            if width <= 0 || height <= 0 {
                continue;
            }
            candidates.push(Detection {
                class_id: best.0,
                score: best.1,
                x: ((f64::from(cx) - 0.5 * f64::from(w)) * f64::from(sx)) as i32,
                y: ((f64::from(cy) - 0.5 * f64::from(h)) * f64::from(sy)) as i32,
                width,
                height,
            });
        }
        // The pinned C++ demo sorts ascending before its class-agnostic NMS.
        candidates.sort_by(|a, b| a.score.total_cmp(&b.score));
        let mut kept: Vec<Detection> = Vec::new();
        for candidate in candidates {
            if kept
                .iter()
                .all(|&earlier| earlier.iou(candidate) <= self.iou)
            {
                kept.push(candidate);
            }
        }
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_global_nms_and_resize_replay() {
        let data = [
            100., 101., 220., 200., // cx
            100., 100., 100., 200., // cy
            50., 50., 25., 25., // w
            40., 40., 30., 30., // h
            0.9, 0.1, 0.6, 0.5, // class 0
            0.1, 0.8, 0.6, 0.1, // class 1
        ];
        let settings = Settings::new((320, 320), (640, 360), 2, 0.5, 0.45).unwrap();
        let actual: Vec<_> = settings
            .decode(&data)
            .unwrap()
            .into_iter()
            .map(Detection::csv)
            .collect();
        assert_eq!(
            actual,
            ["0,0.600000,415,95,50,33", "1,0.800000,152,90,100,45"]
        );
        assert!(settings.decode(&data[..23]).is_err());
    }
}
