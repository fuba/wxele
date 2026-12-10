use crate::model::ChartScale;

pub(crate) fn valid_scatter_coordinates(point: [f64; 2], scales: [&ChartScale; 2]) -> bool {
    point
        .into_iter()
        .zip(scales)
        .all(|(value, scale)| value.is_finite() && (scale.log_base.is_none() || value > 0.))
}

#[derive(Clone, Copy)]
pub(crate) struct ValueScale {
    inner: LinearScale,
    logarithmic: bool,
    reference: f64,
    base: f64,
    explicit_bounds: [Option<f64>; 2],
}
fn relative_log(value: f64, reference: f64) -> f64 {
    if value >= reference * 0.5 && value <= reference * 2. {
        ((value - reference) / reference).ln_1p()
    } else {
        value.ln() - reference.ln()
    }
}
impl ValueScale {
    pub fn new(values: impl Iterator<Item = f64>, settings: &ChartScale) -> Option<Self> {
        Self::with_calendar(values, settings, false)
    }

    pub fn with_calendar(
        values: impl Iterator<Item = f64>,
        settings: &ChartScale,
        calendar: bool,
    ) -> Option<Self> {
        settings.validate().ok()?;
        let Some(base) = settings.log_base else {
            return Some(Self {
                inner: LinearScale::with_calendar(values, settings, calendar)?,
                logarithmic: false,
                reference: 1.,
                base: 0.,
                explicit_bounds: [settings.minimum, settings.maximum],
            });
        };
        let step = base.ln();
        let (data_min, data_max) = values
            .filter(|v| v.is_finite() && *v > 0.)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            });
        let exponent = |v: f64| {
            let e = v / step;
            let rounded = e.round();
            if (e - rounded).abs() <= 1e-12 * e.abs().max(1.) {
                rounded
            } else {
                e
            }
        };
        let reference = settings.minimum.or(settings.maximum).unwrap_or(1.);
        let power_coordinate = |exponent: f64| {
            let power = base.powf(exponent);
            if power.is_normal() {
                relative_log(power, reference)
            } else {
                exponent * step - reference.ln()
            }
        };
        let mut low = settings
            .minimum
            .map(|v| relative_log(v, reference))
            .unwrap_or_else(|| {
                if !data_min.is_finite() {
                    return power_coordinate(0.);
                }
                let power = exponent(data_min.ln()).floor();
                power_coordinate(if base.powf(power) > data_min {
                    power - 1.
                } else {
                    power
                })
            });
        let mut high = settings
            .maximum
            .map(|v| relative_log(v, reference))
            .unwrap_or_else(|| {
                if !data_max.is_finite() {
                    return power_coordinate(1.);
                }
                let power = exponent(data_max.ln()).ceil();
                power_coordinate(if base.powf(power) < data_max {
                    power + 1.
                } else {
                    power
                })
            });
        if low >= high {
            if settings.maximum.is_none() {
                high = low + step;
            } else if settings.minimum.is_none() {
                low = high - step;
            }
        }
        // An automatic decade can extend beyond the positive finite f64 domain.
        let domain_min = relative_log(f64::from_bits(1), reference);
        let domain_max = relative_log(f64::MAX, reference);
        if settings.minimum.is_none() {
            low = low.max(domain_min);
        }
        if settings.maximum.is_none() {
            high = high.min(domain_max);
        }
        if low >= high && settings.minimum.is_none() && settings.maximum.is_none() {
            // A single observation at the upper endpoint needs a decade inward.
            low = (high - step).max(domain_min);
        }
        let inner = LinearScale::new(
            std::iter::empty(),
            &ChartScale {
                minimum: Some(low),
                maximum: Some(high),
                log_base: None,
            },
        )?;
        Some(Self {
            inner,
            logarithmic: true,
            reference,
            base,
            explicit_bounds: [settings.minimum, settings.maximum],
        })
    }
    pub fn accepts(&self, v: f64) -> bool {
        v.is_finite() && (!self.logarithmic || v > 0.)
    }
    pub fn contains(&self, v: f64) -> bool {
        if !self.accepts(v) {
            return false;
        }
        if self.explicit_bounds[0].is_some_and(|minimum| v < minimum)
            || self.explicit_bounds[1].is_some_and(|maximum| v > maximum)
        {
            return false;
        }
        let v = if self.logarithmic {
            relative_log(v, self.reference)
        } else {
            v
        };
        (self.inner.minimum..=self.inner.maximum).contains(&v)
    }
    fn value_at_axis_coordinate(&self, value: f64) -> f64 {
        if !self.logarithmic {
            return value;
        }
        let least = f64::from_bits(1);
        if value <= relative_log(least, self.reference) {
            return least;
        }
        if value >= relative_log(f64::MAX, self.reference) {
            return f64::MAX;
        }
        let exponent = ((value + self.reference.ln()) / self.base.ln()).round();
        let power = self.base.powf(exponent);
        if power.is_normal() && relative_log(power, self.reference) == value {
            return power;
        }
        let number = if value.abs() < 0.5 {
            self.reference + self.reference * value.exp_m1()
        } else {
            (value + self.reference.ln()).exp()
        };
        number.clamp(least, f64::MAX)
    }
    pub fn explicit_settings(&self, original: &ChartScale) -> Option<ChartScale> {
        let settings = ChartScale {
            minimum: Some(
                original
                    .minimum
                    .unwrap_or_else(|| self.value_at_axis_coordinate(self.inner.minimum)),
            ),
            maximum: Some(
                original
                    .maximum
                    .unwrap_or_else(|| self.value_at_axis_coordinate(self.inner.maximum)),
            ),
            log_base: original.log_base,
        };
        settings.validate().ok()?;
        Some(settings)
    }

    pub fn pad_automatic_bounds(self, settings: &ChartScale, padding: f64) -> Self {
        if padding == 0. || (settings.minimum.is_some() && settings.maximum.is_some()) {
            return self;
        }
        let low = self.inner.minimum;
        let high = self.inner.maximum;
        let extra = (high * padding - low * padding)
            / (1.
                - padding
                    * (usize::from(settings.minimum.is_none())
                        + usize::from(settings.maximum.is_none())) as f64);
        let endpoint =
            |coordinate: f64| self.value_at_axis_coordinate(coordinate.clamp(-f64::MAX, f64::MAX));
        let padded = ChartScale {
            minimum: settings.minimum.or_else(|| Some(endpoint(low - extra))),
            maximum: settings.maximum.or_else(|| Some(endpoint(high + extra))),
            log_base: settings.log_base,
        };
        Self::new(std::iter::empty(), &padded).unwrap_or(self)
    }
    pub fn crossing(&self, crossing: crate::model::ChartCrossing) -> f32 {
        use crate::model::ChartCrossing::*;
        match crossing {
            Minimum => 0.,
            Maximum => 1.,
            AutoZero => self.bounded(self.baseline()),
            Value(v) => {
                if self.accepts(v) {
                    self.bounded(v)
                } else {
                    0.
                }
            }
        }
    }
    pub fn ticks(&self, budget: usize) -> Vec<f64> {
        let budget = budget.clamp(2, 10);
        let mut ticks = vec![];
        if self.logarithmic {
            let step = self.base.ln();
            let first = ((self.inner.minimum + self.reference.ln()) / step - 1e-10).ceil();
            let last = ((self.inner.maximum + self.reference.ln()) / step + 1e-10).floor();
            let stride = ((last - first) / budget as f64).ceil().max(1.);
            for i in 0..=budget {
                let exponent = first + i as f64 * stride;
                if exponent > last {
                    break;
                }
                let v = self.base.powf(exponent);
                if self.contains(v) {
                    ticks.push(v);
                }
            }
        } else {
            let power = (self.inner.magnitude.log10() + self.inner.span.log10()
                - (budget as f64).log10())
            .floor();
            let unit = 10f64.powf(power).max(f64::from_bits(1));
            let desired = (self.inner.span / budget as f64) * (self.inner.magnitude / unit);
            let factor = [1., 2., 2.5, 5., 10.]
                .into_iter()
                .find(|v| *v >= desired)
                .unwrap_or(10.);
            let step = unit * factor;
            if step.is_finite() && step > 0. {
                let start = (self.inner.minimum / step).ceil();
                for i in 0..32 {
                    let v = (start + i as f64) * step;
                    if v > self.inner.maximum {
                        break;
                    }
                    if v >= self.inner.minimum && v.is_finite() && ticks.last() != Some(&v) {
                        ticks.push(if v == 0. { 0. } else { v });
                    }
                }
            }
        }
        // Very narrow linear ranges can round several grid positions to one
        // floating-point value. Label both bounds when the grid cannot span it.
        if ticks.is_empty() || (!self.logarithmic && ticks.len() == 1) {
            ticks.clear();
            for (explicit, bound) in self
                .explicit_bounds
                .into_iter()
                .zip([self.inner.minimum, self.inner.maximum])
            {
                let v = explicit.unwrap_or_else(|| self.value_at_axis_coordinate(bound));
                if ticks.last() != Some(&v) {
                    ticks.push(v);
                }
            }
        }
        ticks
    }
    pub fn ticks_with_unit(&self, budget: usize, unit: Option<f64>) -> Vec<f64> {
        let Some(unit) = unit.filter(|u| u.is_finite() && *u > 0.) else {
            return self.ticks(budget);
        };
        self.fixed_ticks(budget, unit, 1.)
    }

    fn fixed_ticks(&self, budget: usize, unit: f64, subdivisions: f64) -> Vec<f64> {
        if self.logarithmic {
            let step = unit * self.base.ln() / self.inner.magnitude;
            if step == 0. {
                return self.ticks(budget);
            }
            let mut ticks = Vec::new();
            for coordinate in self.ticks_from_unit(budget, step, self.inner.minimum, subdivisions) {
                let value = if coordinate == self.inner.minimum {
                    self.explicit_bounds[0]
                        .unwrap_or_else(|| self.value_at_axis_coordinate(coordinate))
                } else if coordinate == self.inner.maximum {
                    self.explicit_bounds[1]
                        .unwrap_or_else(|| self.value_at_axis_coordinate(coordinate))
                } else {
                    self.value_at_axis_coordinate(coordinate)
                };
                if self.contains(value) && ticks.last() != Some(&value) {
                    ticks.push(value);
                }
            }
            return ticks;
        }
        self.ticks_from_unit(
            budget,
            unit / self.inner.magnitude,
            self.inner.minimum,
            subdivisions,
        )
    }
    fn ticks_from_unit(
        &self,
        budget: usize,
        normalized: f64,
        anchor: f64,
        subdivisions: f64,
    ) -> Vec<f64> {
        if normalized == 0. {
            return self.ticks(budget);
        }
        if normalized.is_infinite() {
            // The interval exceeds the entire finite axis. The only possible
            // tick from the requested lattice is its anchor.
            return (self.inner.minimum..=self.inner.maximum)
                .contains(&anchor)
                .then_some(if anchor == 0. { 0. } else { anchor })
                .into_iter()
                .collect();
        }
        let count = self.inner.span / normalized;
        let step = if !count.is_finite() {
            self.inner.span / 255.
        } else {
            let blocks = count / 255.;
            let rounded = blocks.round();
            let blocks = if (blocks - rounded).abs() <= blocks * (4. * f64::EPSILON) {
                rounded
            } else {
                blocks.ceil()
            };
            let mut stride = blocks.max(1.);
            // Avoid sampling only major ticks when thinning automatic subdivisions.
            if subdivisions > 1. && stride % subdivisions == 0. {
                stride += 1.;
            }
            normalized * stride
        };
        let mut ticks = Vec::new();
        let tolerance = (self.inner.span * (4. * f64::EPSILON))
            .max(self.inner.low.abs() * f64::EPSILON)
            .min(step * 0.25);
        let phase = (anchor / self.inner.magnitude - self.inner.low).rem_euclid(step);
        let phase = if phase <= tolerance || step - phase <= tolerance {
            0.
        } else {
            phase
        };
        for i in 0..=255 {
            let offset = if i == 0 {
                phase
            } else {
                phase + i as f64 * step
            };
            let at_end = (offset - self.inner.span).abs() <= tolerance;
            if offset > self.inner.span && !at_end {
                break;
            }
            let value = if offset == 0. {
                self.inner.minimum
            } else if at_end {
                self.inner.maximum
            } else {
                let delta = offset * self.inner.magnitude;
                let value = if delta.is_finite() {
                    self.inner.minimum + delta
                } else {
                    (self.inner.low + offset) * self.inner.magnitude
                };
                value.clamp(self.inner.minimum, self.inner.maximum)
            };
            if ticks.last() != Some(&value) {
                ticks.push(if value == 0. { 0. } else { value });
            }
        }
        ticks
    }
    pub fn baseline(&self) -> f64 {
        if self.logarithmic { 1. } else { 0. }
    }
    pub fn minor_ticks(
        &self,
        budget: usize,
        major: &[f64],
        unit: Option<f64>,
        major_unit: Option<f64>,
    ) -> Vec<f64> {
        let fixed = unit.filter(|unit| unit.is_finite() && *unit > 0.);
        let major_unit = major_unit.filter(|unit| unit.is_finite() && *unit > 0.);
        let automatic = major_unit.map(|unit| unit / 5.).filter(|&unit| unit > 0.);
        let ticks = if let Some(unit) = fixed.or(automatic) {
            let subdivisions = if fixed.is_none() {
                5.
            } else {
                let interval = major_unit.or_else(|| {
                    let [first, second, ..] = major else {
                        return None;
                    };
                    Some(if self.logarithmic {
                        relative_log(*second, *first) / self.base.ln()
                    } else {
                        second - first
                    })
                });
                // Find the repeat period of overlapping ticks in minor-tick units.
                // Only periods within the drawing budget can affect the stride.
                interval.map_or(1., |interval| {
                    (1..=256)
                        .map(f64::from)
                        .find(|&period| {
                            let index = (unit / interval) * period;
                            index.is_finite()
                                && index.round() >= 1.
                                && (index - index.round()).abs() <= index * 1e-10
                        })
                        .unwrap_or(1.)
                })
            };
            self.fixed_ticks(budget, unit, subdivisions)
        } else if self.logarithmic {
            self.logarithmic_minor_ticks()
        } else {
            if let [first, second, ..] = major {
                // Automatic major ticks can start inside the axis bounds.
                let interval = second - first;
                let unit = if interval.is_finite() {
                    (interval / self.inner.magnitude) / 5.
                } else {
                    (second / self.inner.magnitude - first / self.inner.magnitude) / 5.
                };
                if unit.is_finite() && unit > 0. {
                    self.ticks_from_unit(budget, unit, *first, 5.)
                } else {
                    vec![]
                }
            } else {
                vec![]
            }
        };
        let major_positions: Vec<_> = major.iter().map(|value| self.bounded(*value)).collect();
        let mut previous: Option<f32> = None;
        ticks
            .into_iter()
            .filter(|value| {
                let fraction = self.bounded(*value);
                let on_fixed_major = major_unit.is_some_and(|unit| {
                    let index = if self.logarithmic {
                        let delta = self.explicit_bounds[0].map_or_else(
                            || relative_log(*value, self.reference) - self.inner.minimum,
                            |origin| relative_log(*value, origin),
                        );
                        delta / (unit * self.base.ln())
                    } else {
                        let delta = *value - self.inner.minimum;
                        if delta.is_finite() {
                            delta / unit
                        } else {
                            *value / unit - self.inner.minimum / unit
                        }
                    };
                    (index - index.round()).abs()
                        <= (index.abs() * f64::EPSILON * 8.).clamp(1e-10, 1e-5)
                });
                if previous.is_some_and(|position| position == fraction)
                    || on_fixed_major
                    || major_positions
                        .iter()
                        .any(|position| (position - fraction).abs() < 1e-6)
                {
                    return false;
                }
                previous = Some(fraction);
                true
            })
            .collect()
    }
    fn logarithmic_minor_ticks(&self) -> Vec<f64> {
        let subdivisions = (self.base.ceil() as usize).saturating_sub(2).max(1);
        let step = self.base.ln();
        let reference = self.reference.ln();
        let low = self.inner.minimum;
        let high = self.inner.maximum;
        // Reconstructing an absolute log can round across a power boundary.
        // Search one extra interval on each end and clip in relative coordinates.
        let first = ((low + reference) / step).floor() - 1.;
        let last = ((high + reference) / step).floor() + 1.;
        let count = ((last - first + 1.) as usize).saturating_mul(subdivisions);
        let candidate = |index: usize| {
            let exponent = first + (index / subdivisions) as f64;
            let multiplier = if self.base == 2. {
                self.base.sqrt()
            } else {
                (index % subdivisions + 2) as f64
            };
            let power = self.base.powf(exponent);
            let value = power * multiplier;
            if power.is_normal() && value.is_finite() {
                (relative_log(value, self.reference), Some(value))
            } else {
                ((exponent * step - reference) + multiplier.ln(), None)
            }
        };
        let boundary = |bound: f64, inclusive: bool| {
            let (mut start, mut end) = (0, count);
            while start < end {
                let mid = start + (end - start) / 2;
                let (value, _) = candidate(mid);
                if value < bound || (inclusive && value == bound) {
                    start = mid + 1;
                } else {
                    end = mid;
                }
            }
            start
        };
        let start = boundary(low, true);
        let end = boundary(high, false);
        let mut stride = end.saturating_sub(start).div_ceil(255).max(1);
        // A stride sharing a factor with the number of subdivisions samples
        // only a subset of multipliers in every logarithmic interval.
        let coprime = |mut left: usize, mut right: usize| {
            while right != 0 {
                (left, right) = (right, left % right);
            }
            left == 1
        };
        while !coprime(stride, subdivisions) {
            stride += 1;
        }
        (start..end)
            .step_by(stride)
            .map(|index| {
                let (coordinate, value) = candidate(index);
                value.unwrap_or_else(|| self.value_at_axis_coordinate(coordinate))
            })
            .filter(|value| {
                if !self.contains(*value) {
                    return false;
                }
                let fraction = self.bounded(*value);
                fraction > 0. && fraction < 1.
            })
            .collect()
    }
    pub fn bounded(&self, v: f64) -> f32 {
        self.inner.bounded(if self.logarithmic {
            relative_log(v, self.reference)
        } else {
            v
        })
    }
    pub fn clip_segment(&self, mut a: [f64; 2], mut b: [f64; 2]) -> Option<[[f64; 2]; 2]> {
        if !self.accepts(a[1]) || !self.accepts(b[1]) {
            return None;
        }
        if self.logarithmic {
            a[1] = relative_log(a[1], self.reference);
            b[1] = relative_log(b[1], self.reference);
        }
        self.inner.clip_segment(a, b)
    }

    pub fn clip_polygon(&self, mut points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
        if self.logarithmic {
            for point in &mut points {
                point[1] = relative_log(point[1], self.reference);
            }
        }
        for (bound, lower) in [(self.inner.minimum, true), (self.inner.maximum, false)] {
            let Some(&last) = points.last() else { break };
            let inside = |point: [f64; 2]| {
                if lower {
                    point[1] >= bound
                } else {
                    point[1] <= bound
                }
            };
            let mut previous = last;
            let mut clipped = Vec::with_capacity(points.len());
            for point in points {
                let (was_inside, is_inside) = (inside(previous), inside(point));
                if was_inside != is_inside {
                    clipped.push([axis_intersection_x(previous, point, bound), bound]);
                }
                if is_inside {
                    clipped.push(point);
                }
                previous = point;
            }
            points = clipped;
        }
        for point in &mut points {
            point[1] = f64::from(self.inner.bounded(point[1]));
        }
        points
    }

    pub fn clip_xy_segment(
        &self,
        y: &Self,
        mut a: [f64; 2],
        mut b: [f64; 2],
    ) -> Option<[[f64; 2]; 2]> {
        for (axis, scale) in [self, y].into_iter().enumerate() {
            if !scale.accepts(a[axis]) || !scale.accepts(b[axis]) {
                return None;
            }
            if scale.logarithmic {
                a[axis] = relative_log(a[axis], scale.reference);
                b[axis] = relative_log(b[axis], scale.reference);
            }
        }
        for (axis, scale) in [self, y].into_iter().enumerate() {
            let other = 1 - axis;
            for (bound, lower) in [(scale.inner.minimum, true), (scale.inner.maximum, false)] {
                let outside = |value| if lower { value < bound } else { value > bound };
                let (out_a, out_b) = (outside(a[axis]), outside(b[axis]));
                if out_a && out_b {
                    return None;
                }
                if out_a || out_b {
                    let crossing =
                        axis_intersection_x([a[other], a[axis]], [b[other], b[axis]], bound);
                    let point = if out_a { &mut a } else { &mut b };
                    point[axis] = bound;
                    point[other] = crossing;
                }
            }
        }
        Some([a, b].map(|point| {
            [
                f64::from(self.inner.bounded(point[0])),
                f64::from(y.inner.bounded(point[1])),
            ]
        }))
    }
}

pub(crate) fn clip_horizontal_segment(
    [a, b]: [[f64; 2]; 2],
    [left, right]: [f64; 2],
) -> Option<[[f64; 2]; 2]> {
    if a[0].max(b[0]) < left || a[0].min(b[0]) > right {
        return None;
    }
    Some([a, b].map(|point| {
        let x = point[0].clamp(left, right);
        if x == point[0] {
            point
        } else {
            [x, axis_intersection_x([a[1], a[0]], [b[1], b[0]], x)]
        }
    }))
}

pub(crate) fn clip_horizontal_polygon(
    mut points: Vec<[f64; 2]>,
    [left, right]: [f64; 2],
) -> Vec<[f64; 2]> {
    for (bound, lower) in [(left, true), (right, false)] {
        let Some(&last) = points.last() else { break };
        let inside = |point: [f64; 2]| {
            if lower {
                point[0] >= bound
            } else {
                point[0] <= bound
            }
        };
        let mut previous = last;
        let mut clipped = Vec::with_capacity(points.len());
        for point in points {
            let (was_inside, is_inside) = (inside(previous), inside(point));
            if was_inside != is_inside {
                let y =
                    axis_intersection_x([previous[1], previous[0]], [point[1], point[0]], bound);
                clipped.push([bound, y]);
            }
            if is_inside {
                clipped.push(point);
            }
            previous = point;
        }
        points = clipped;
    }
    points
}

fn axis_intersection_x(a: [f64; 2], b: [f64; 2], value: f64) -> f64 {
    let magnitude = a[1]
        .abs()
        .max(b[1].abs())
        .max(value.abs())
        .max(f64::MIN_POSITIVE);
    let t = (value / magnitude - a[1] / magnitude) / (b[1] / magnitude - a[1] / magnitude);
    a[0] * (1. - t) + b[0] * t
}

#[derive(Clone, Copy)]
pub(crate) struct LinearScale {
    minimum: f64,
    maximum: f64,
    magnitude: f64,
    low: f64,
    span: f64,
}
impl LinearScale {
    pub fn new(values: impl Iterator<Item = f64>, settings: &ChartScale) -> Option<Self> {
        Self::with_calendar(values, settings, false)
    }

    fn with_calendar(
        values: impl Iterator<Item = f64>,
        settings: &ChartScale,
        calendar: bool,
    ) -> Option<Self> {
        settings.validate().ok()?;
        let initial = if calendar {
            (f64::INFINITY, f64::NEG_INFINITY)
        } else {
            (0., 0.)
        };
        let (mut min, mut max) = values
            .filter(|v| v.is_finite())
            .fold(initial, |(a, b), v| (a.min(v), b.max(v)));
        min = settings.minimum.unwrap_or(min);
        max = settings.maximum.unwrap_or(max);
        if min >= max {
            if settings.maximum.is_none() {
                max = if calendar {
                    min + 1.
                } else if min == 0. {
                    1.
                } else {
                    (min + min.abs() * 0.1).min(f64::MAX)
                };
                if max == min {
                    max = min.next_up();
                }
            } else if settings.minimum.is_none() {
                min = if calendar {
                    max - 1.
                } else if max == 0. {
                    -1.
                } else {
                    (max - max.abs() * 0.1).max(-f64::MAX)
                };
                if min == max {
                    min = max.next_down();
                }
            }
        }
        let magnitude = min.abs().max(max.abs()).max(f64::MIN_POSITIVE);
        let low = min / magnitude;
        let difference = max - min;
        let span = if difference.is_finite() {
            difference / magnitude
        } else {
            max / magnitude - low
        };
        (span > 0. && span.is_finite()).then_some(Self {
            minimum: min,
            maximum: max,
            magnitude,
            low,
            span,
        })
    }
    pub fn bounded(&self, value: f64) -> f32 {
        if value <= self.minimum {
            0.
        } else if value >= self.maximum {
            1.
        } else {
            let difference = value - self.minimum;
            let offset = if difference.is_finite() {
                difference / self.magnitude
            } else {
                value / self.magnitude - self.low
            };
            (offset / self.span).clamp(0., 1.) as f32
        }
    }
    /// Clip in the data domain before converting to f32, including huge outliers.
    pub fn clip_segment(&self, a: [f64; 2], b: [f64; 2]) -> Option<[[f64; 2]; 2]> {
        if a[1] < self.minimum && b[1] < self.minimum || a[1] > self.maximum && b[1] > self.maximum
        {
            return None;
        }
        let mut out = [a, b];
        for point in &mut out {
            let value = point[1].clamp(self.minimum, self.maximum);
            if value != point[1] {
                point[0] = axis_intersection_x(a, b, value);
            }
            point[1] = self.bounded(value) as f64;
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubble_padding_reserves_each_automatic_edge_and_preserves_fixed_edges() {
        for settings in [
            ChartScale::default(),
            ChartScale {
                log_base: Some(10.),
                ..Default::default()
            },
            ChartScale {
                minimum: Some(1.),
                ..Default::default()
            },
        ] {
            let scale = ValueScale::new([1., 100.].into_iter(), &settings).unwrap();
            let bounds = scale.explicit_settings(&settings).unwrap();
            let padded = scale.pad_automatic_bounds(&settings, 0.125);
            let low = padded.bounded(bounds.minimum.unwrap());
            assert!(
                (low - if settings.minimum.is_some() {
                    0.
                } else {
                    0.125
                })
                .abs()
                    < 0.001
            );
            assert!((padded.bounded(bounds.maximum.unwrap()) - 0.875).abs() < 0.001);
        }
    }
    #[test]
    fn bubble_padding_keeps_the_representable_end_when_the_other_end_overflows() {
        let settings = ChartScale::default();
        let scale = ValueScale::new([0., f64::MAX].into_iter(), &settings).unwrap();
        let padded = scale.pad_automatic_bounds(&settings, 0.125);
        let limits = padded.explicit_settings(&settings).unwrap();
        assert_eq!(limits.maximum, Some(f64::MAX));
        assert!(limits.minimum.unwrap() < 0.);
        assert!(padded.bounded(0.) > 0.);
    }

    #[test]
    fn crossing_positions_use_numeric_bounds_and_logarithmic_coordinates() {
        use crate::model::ChartCrossing::*;
        let s = ValueScale::new(
            [-10., 30.].into_iter(),
            &ChartScale {
                minimum: Some(-10.),
                maximum: Some(30.),
                log_base: None,
            },
        )
        .unwrap();
        assert_eq!(s.crossing(AutoZero), 0.25);
        assert_eq!(s.crossing(Minimum), 0.);
        assert_eq!(s.crossing(Maximum), 1.);
        assert_eq!(s.crossing(Value(10.)), 0.5);
        assert_eq!(s.crossing(Value(1e300)), 1.);
        assert_eq!(s.crossing(Value(-1e300)), 0.);
        let s = ValueScale::new(
            [0.1, 100.].into_iter(),
            &ChartScale {
                minimum: Some(0.1),
                maximum: Some(100.),
                log_base: Some(10.),
            },
        )
        .unwrap();
        assert!((s.crossing(AutoZero) - 1. / 3.).abs() < 1e-6);
        assert!((s.crossing(Value(10.)) - 2. / 3.).abs() < 1e-6);
        assert!(Value(0.).validate(true).is_err());
        assert!(Value(f64::NAN).validate(false).is_err());
    }
    #[test]
    fn fixed_major_units_start_at_the_lower_bound_and_bound_dense_work() {
        let scale = ValueScale::new(
            [3., 16.].into_iter(),
            &ChartScale {
                minimum: Some(3.),
                maximum: Some(16.),
                log_base: None,
            },
        )
        .unwrap();
        assert_eq!(scale.ticks_with_unit(6, Some(5.)), vec![3., 8., 13.]);
        for unit in [1e-300, 1e-10, 0.25] {
            let ticks = scale.ticks_with_unit(6, Some(unit));
            assert!(!ticks.is_empty() && ticks.len() <= 256);
            assert!(ticks.iter().all(|v| v.is_finite() && *v >= 3. && *v <= 16.));
            assert!(ticks.windows(2).all(|w| w[0] < w[1]));
        }
        for unit in [0., -1., f64::INFINITY, f64::NAN] {
            assert!(crate::model::validate_chart_major_unit(Some(unit)).is_err());
        }
    }
    #[test]
    fn fixed_interval_larger_than_a_tiny_axis_keeps_only_its_anchor() {
        let axis = ValueScale::new(
            [1e-300, 2e-300].into_iter(),
            &ChartScale {
                minimum: Some(1e-300),
                maximum: Some(2e-300),
                ..Default::default()
            },
        )
        .unwrap();
        let major = axis.ticks_with_unit(6, Some(1e300));
        assert_eq!(major, [1e-300]);
        assert!(axis.minor_ticks(6, &major, Some(1e300), None).is_empty());
    }

    #[test]
    fn dense_automatic_minor_ticks_remain_visible_between_major_ticks() {
        let scale = ValueScale::new(
            [0., 255.].into_iter(),
            &ChartScale {
                minimum: Some(0.),
                maximum: Some(255.),
                ..Default::default()
            },
        )
        .unwrap();
        let major = scale.ticks_with_unit(6, Some(1.));
        let minor = scale.minor_ticks(6, &major, None, None);
        assert!(!minor.is_empty());
        assert!(minor.len() <= 256);
        assert!((minor[0] - 1.2).abs() < 1e-9);
        assert!(minor.iter().all(|tick| (tick - tick.round()).abs() > 1e-6));
        let fixed = scale.minor_ticks(6, &major, Some(0.2), None);
        assert!(!fixed.is_empty());
        assert!(fixed.len() <= 256);
        assert!(fixed.iter().all(|tick| (tick - tick.round()).abs() > 1e-6));
    }

    #[test]
    fn automatic_minor_ticks_use_the_fixed_unit_before_major_ticks_are_thinned() {
        let axis = ValueScale::new(
            std::iter::empty(),
            &ChartScale {
                minimum: Some(0.),
                maximum: Some(1000.),
                log_base: None,
            },
        )
        .unwrap();
        let major = axis.ticks_with_unit(6, Some(1.));
        assert_eq!(major[1], 4.);
        let minor = axis.minor_ticks(6, &major, None, Some(1.));
        assert!((minor[0] - 4.2).abs() < 1e-9);
        assert!(axis.minor_ticks(6, &major, Some(1.), Some(1.)).is_empty());
        assert!(minor.len() <= 256);
    }

    #[test]
    fn fixed_minor_tick_sampling_avoids_the_major_overlap_period() {
        let axis = ValueScale::new(
            std::iter::empty(),
            &ChartScale {
                minimum: Some(0.),
                maximum: Some(900.),
                log_base: None,
            },
        )
        .unwrap();
        let major = axis.ticks_with_unit(6, Some(2.));
        let minor = axis.minor_ticks(6, &major, Some(3.), Some(2.));
        assert_eq!(minor.first(), Some(&9.));
        assert!(
            minor
                .iter()
                .all(|value| (value.rem_euclid(6.) - 3.).abs() < 1e-9)
        );
    }

    #[test]
    fn thinned_logarithmic_major_ticks_reserve_positions_from_an_explicit_minimum() {
        let axis = ValueScale::new(
            std::iter::empty(),
            &ChartScale {
                minimum: Some(3.),
                maximum: Some(3e100),
                log_base: Some(10.),
            },
        )
        .unwrap();
        let major = axis.ticks_with_unit(6, Some(0.25));
        assert!(
            axis.minor_ticks(6, &major, Some(0.25), Some(0.25))
                .is_empty()
        );
        let minor = axis.minor_ticks(6, &major, None, Some(0.25));
        assert!(!minor.is_empty());
        assert!(minor.iter().all(|&value| {
            let index = relative_log(value, 3.) / (0.25 * 10_f64.ln());
            (index - index.round()).abs() > 1e-6
        }));
    }

    #[test]
    fn dense_fixed_log_minor_ticks_remain_visible_with_automatic_major_ticks() {
        let axis = ValueScale::new(
            std::iter::empty(),
            &ChartScale {
                minimum: Some(1.),
                maximum: Some(1e51),
                log_base: Some(10.),
            },
        )
        .unwrap();
        let major = axis.ticks_with_unit(6, None);
        let minor = axis.minor_ticks(6, &major, Some(0.01), None);
        assert!(minor.len() > 100 && minor.len() <= 256);
        assert!(minor.iter().all(|&tick| {
            let position = axis.bounded(tick);
            major
                .iter()
                .all(|&main| (axis.bounded(main) - position).abs() >= 1e-6)
        }));
    }

    #[test]
    fn automatic_log_minor_ticks_sample_all_multipliers_after_thinning() {
        let axis = ValueScale::new(
            std::iter::empty(),
            &ChartScale {
                minimum: Some(1.),
                maximum: Some(1e255),
                log_base: Some(10.),
            },
        )
        .unwrap();
        let ticks = axis.minor_ticks(6, &[], None, None);
        assert!(ticks.len() <= 255);
        let mut multipliers = [false; 8];
        for value in ticks {
            let exponent = value.log10().floor();
            let multiplier = (value / 10_f64.powf(exponent)).round() as usize;
            multipliers[multiplier - 2] = true;
        }
        assert!(multipliers.into_iter().all(|seen| seen));
    }

    #[test]
    fn narrow_log_axis_keeps_all_visible_minor_ticks() {
        let axis = ValueScale::new(
            [899.5, 910.5].into_iter(),
            &ChartScale {
                minimum: Some(899.5),
                maximum: Some(910.5),
                log_base: Some(1000.),
            },
        )
        .unwrap();
        let ticks = axis.minor_ticks(6, &[], None, None);
        assert_eq!(ticks.len(), 11);
        for (tick, expected) in ticks.into_iter().zip(900..=910) {
            assert_eq!(tick, f64::from(expected));
        }
    }

    #[test]
    fn base_two_minor_ticks_bisect_major_ticks_on_the_log_axis() {
        let axis = ValueScale::new(
            [1., 8.].into_iter(),
            &ChartScale {
                log_base: Some(2.),
                ..Default::default()
            },
        )
        .unwrap();
        let major = axis.ticks(6);
        let minor = axis.minor_ticks(6, &major, None, None);
        assert_eq!(minor.len(), 3);
        for (tick, pair) in minor.into_iter().zip(major.windows(2)) {
            let midpoint = (axis.bounded(pair[0]) + axis.bounded(pair[1])) / 2.;
            assert!((axis.bounded(tick) - midpoint).abs() < 1e-6);
        }
    }

    #[test]
    fn fixed_log_major_unit_steps_in_exponents_from_the_lower_limit() {
        let axis = ValueScale::new(
            std::iter::empty(),
            &ChartScale {
                minimum: Some(2.),
                maximum: Some(2000.),
                log_base: Some(10.),
            },
        )
        .unwrap();
        let ticks = axis.ticks_with_unit(6, Some(2.));
        assert_eq!(ticks.len(), 2);
        assert_eq!(ticks[0], 2.);
        assert!((ticks[1] - 200.).abs() < 1e-10);
        assert!(axis.ticks_with_unit(6, Some(0.0001)).len() <= 256);
        let minor = axis.minor_ticks(6, &ticks, Some(1.), None);
        assert_eq!(minor.len(), 2);
        assert!((minor[0] - 20.).abs() < 1e-10);
        assert_eq!(minor[1], 2000.);
        let automatic = axis.minor_ticks(6, &ticks, None, Some(2.));
        assert_eq!(automatic.len(), 6);
        assert!((automatic[0] - 2. * 10f64.powf(0.4)).abs() < 1e-10);
    }

    #[test]
    fn log_minor_tick_remains_inside_a_few_ulps_of_axis_range() {
        let axis = ValueScale::new(
            std::iter::empty(),
            &ChartScale {
                minimum: Some(900f64.next_down()),
                maximum: Some(900f64.next_up()),
                log_base: Some(1000.),
            },
        )
        .unwrap();
        assert_eq!(axis.minor_ticks(6, &[], None, None), [900.]);
    }

    #[test]
    fn log_major_ticks_exclude_powers_just_outside_explicit_bounds() {
        for (minimum, maximum) in [(10f64.next_up(), 11.), (9., 10f64.next_down())] {
            let axis = ValueScale::new(
                std::iter::empty(),
                &ChartScale {
                    minimum: Some(minimum),
                    maximum: Some(maximum),
                    log_base: Some(10.),
                },
            )
            .unwrap();
            let ticks = axis.ticks(6);
            assert_eq!(ticks, [minimum, maximum]);
            assert!(ticks.iter().all(|&tick| axis.contains(tick)));
            assert!(!ticks.contains(&10.));
        }
    }

    #[test]
    fn automatic_log_minimum_keeps_the_power_below_an_adjacent_explicit_maximum() {
        let maximum = 10f64.next_up();
        let axis = ValueScale::new(
            [10., maximum].into_iter(),
            &ChartScale {
                minimum: None,
                maximum: Some(maximum),
                log_base: Some(10.),
            },
        )
        .unwrap();
        assert!(axis.contains(10.));
        assert!(axis.contains(maximum));
        assert_eq!(axis.bounded(10.), 0.);
        assert_eq!(axis.bounded(maximum), 1.);
    }

    #[test]
    fn automatic_log_bounds_include_values_just_outside_powers() {
        let values = [10f64.next_down(), 100f64.next_up()];
        let settings = ChartScale {
            log_base: Some(10.),
            ..Default::default()
        };
        let axis = ValueScale::new(values.into_iter(), &settings).unwrap();
        assert!(values.into_iter().all(|value| axis.contains(value)));
        assert_eq!(axis.ticks(6), [1., 10., 100., 1000.]);
        let fixed = axis.explicit_settings(&settings).unwrap();
        assert_eq!((fixed.minimum, fixed.maximum), (Some(1.), Some(1000.)));
        let fixed_axis = ValueScale::new(values.into_iter(), &fixed).unwrap();
        assert_eq!(fixed_axis.ticks(6), axis.ticks(6));
    }

    #[test]
    fn automatic_minor_units_subdivide_the_major_tick_lattice() {
        let scale = ValueScale::new(
            [3.2, 12.3].into_iter(),
            &ChartScale {
                minimum: Some(3.2),
                maximum: Some(12.3),
                ..Default::default()
            },
        )
        .unwrap();
        let ticks = scale.minor_ticks(6, &[5., 10.], None, None);
        let expected = [4., 6., 7., 8., 9., 11., 12.];
        assert_eq!(ticks.len(), expected.len());
        assert!(
            ticks
                .iter()
                .zip(expected)
                .all(|(value, expected)| (value - expected).abs() < 1e-12)
        );
        assert_eq!(scale.minor_ticks(6, &[5., 10.], Some(3.), None)[0], 3.2);
        let wide = ValueScale::new(
            [-1e308, 1e308].into_iter(),
            &ChartScale {
                minimum: Some(-1e308),
                maximum: Some(1e308),
                ..Default::default()
            },
        )
        .unwrap();
        let ticks = wide.minor_ticks(6, &[-1e308, 1e308], None, None);
        assert_eq!(ticks.len(), 4);
        for (tick, expected) in ticks.into_iter().zip([0.2, 0.4, 0.6, 0.8]) {
            assert!((wide.bounded(tick) - expected).abs() < 1e-6);
        }
        let smallest = f64::from_bits(1);
        let maximum = smallest * 3.;
        let tiny = ValueScale::new(
            [0., maximum].into_iter(),
            &ChartScale {
                minimum: Some(0.),
                maximum: Some(maximum),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            tiny.minor_ticks(6, &[0., maximum], None, None),
            [smallest, 2. * smallest],
        );
        assert_eq!(tiny.ticks(6), [0., smallest, 2. * smallest, maximum]);
    }

    #[test]
    fn narrow_axis_centers_middle_tick_at_large_offset() {
        let min = 1e16;
        let max = min + 4.;
        let axis = ValueScale::new(
            [min, max].into_iter(),
            &ChartScale {
                minimum: Some(min),
                maximum: Some(max),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(axis.bounded(min + 2.), 0.5);
        assert_eq!(axis.ticks_with_unit(6, Some(2.)), [min, min + 2., max]);
    }

    #[test]
    fn fixed_major_units_include_decimal_endpoints_without_overshooting() {
        for (minimum, maximum, unit, expected, at_end) in [
            (0.1, 0.3, 0.1, 3, true),
            (-0.3, -0.1, 0.1, 3, true),
            (0.1, 25.6, 0.1, 256, true),
            (0.1, 0.29, 0.1, 2, false),
        ] {
            let scale = ValueScale::new(
                [minimum, maximum].into_iter(),
                &ChartScale {
                    minimum: Some(minimum),
                    maximum: Some(maximum),
                    ..Default::default()
                },
            )
            .unwrap();
            let ticks = scale.ticks_with_unit(6, Some(unit));
            assert_eq!(ticks.len(), expected);
            assert_eq!(ticks[0], minimum);
            assert_eq!(ticks.last() == Some(&maximum), at_end);
            assert!(ticks.windows(2).all(|pair| pair[0] < pair[1]));
        }
    }

    #[test]
    fn numeric_ticks_are_finite_bounded_and_include_logarithmic_powers() {
        let s = ValueScale::new(
            [-10., 50.].into_iter(),
            &ChartScale {
                minimum: Some(-10.),
                maximum: Some(50.),
                log_base: None,
            },
        )
        .unwrap();
        assert_eq!(s.ticks(6), vec![-10., 0., 10., 20., 30., 40., 50.]);
        for (min, max) in [
            (-f64::MAX, f64::MAX),
            (0., f64::from_bits(2)),
            (1e300, 1e300f64.next_up()),
        ] {
            let s = ValueScale::new(
                [min, max].into_iter(),
                &ChartScale {
                    minimum: Some(min),
                    maximum: Some(max),
                    log_base: None,
                },
            )
            .unwrap();
            let ticks = s.ticks(6);
            assert!(!ticks.is_empty() && ticks.len() <= 32);
            assert!(
                ticks
                    .iter()
                    .all(|v| v.is_finite() && *v >= min && *v <= max)
            );
            assert!(ticks.windows(2).all(|p| p[0] < p[1]));
        }
        let s = ValueScale::new(
            [1., 1000.].into_iter(),
            &ChartScale {
                minimum: Some(1.),
                maximum: Some(1000.),
                log_base: Some(10.),
            },
        )
        .unwrap();
        assert_eq!(s.ticks(3), vec![1., 10., 100., 1000.]);
    }

    #[test]
    fn automatic_linear_ticks_span_adjacent_representable_bounds() {
        for minimum in [0.1_f64, 1e12, 1e300] {
            let maximum = minimum.next_up();
            let scale = ValueScale::new(
                std::iter::empty(),
                &ChartScale {
                    minimum: Some(minimum),
                    maximum: Some(maximum),
                    log_base: None,
                },
            )
            .unwrap();
            assert_eq!(scale.ticks(6), [minimum, maximum]);
            assert_eq!(scale.ticks_with_unit(6, Some(f64::MAX)), [minimum]);
        }
    }
    #[test]
    fn logarithmic_positions_are_even_for_powers_and_nearby_huge_values() {
        for base in [2f64, 2.5, 10., 1000.] {
            let values = (0..=3).map(|i| base.powi(i)).collect::<Vec<_>>();
            let s = ValueScale::new(
                values.iter().copied(),
                &ChartScale {
                    minimum: Some(1.),
                    maximum: Some(base.powi(3)),
                    log_base: Some(base),
                },
            )
            .unwrap();
            for (i, v) in values.iter().enumerate() {
                assert!((s.bounded(*v) - i as f32 / 3.).abs() < 1e-6);
            }
            assert_eq!(s.baseline(), 1.);
        }
        for min in [1e-300f64, 1e300, f64::MAX.next_down()] {
            let max = min.next_up();
            let s = ValueScale::new(
                [min, max].into_iter(),
                &ChartScale {
                    minimum: Some(min),
                    maximum: Some(max),
                    log_base: Some(10.),
                },
            )
            .unwrap();
            assert_eq!(s.bounded(min), 0.);
            assert_eq!(s.bounded(max), 1.);
        }
        let s = ValueScale::new(
            [1e-300, 1e300].into_iter(),
            &ChartScale {
                minimum: Some(1e-300),
                maximum: Some(1e300),
                log_base: Some(10.),
            },
        )
        .unwrap();
        assert!((s.bounded(1.) - 0.5).abs() < 1e-6);
    }
    #[test]
    fn logarithmic_ticks_fall_back_to_finite_axis_endpoints() {
        for (minimum, maximum) in [(1.01e308, f64::MAX), (f64::from_bits(1), f64::from_bits(2))] {
            let scale = ValueScale::new(
                [minimum, maximum].into_iter(),
                &ChartScale {
                    minimum: Some(minimum),
                    maximum: Some(maximum),
                    log_base: Some(10.),
                },
            )
            .unwrap();
            assert_eq!(scale.ticks(6), [minimum, maximum]);
        }
    }

    #[test]
    fn logarithmic_auto_bounds_use_the_finite_data_domain() {
        let settings = ChartScale {
            log_base: Some(10.),
            ..Default::default()
        };
        let least = f64::from_bits(1);
        let near_max = f64::MAX.next_down();
        for (settings, observed) in [
            (settings.clone(), least),
            (settings.clone(), f64::MAX),
            (
                ChartScale {
                    minimum: Some(near_max),
                    ..settings.clone()
                },
                f64::MAX,
            ),
            (
                ChartScale {
                    maximum: Some(least.next_up()),
                    ..settings
                },
                least,
            ),
        ] {
            let scale = ValueScale::new(std::iter::once(observed), &settings).unwrap();
            assert!(scale.contains(observed));
            assert_eq!(
                scale.bounded(observed),
                if observed == least { 0. } else { 1. }
            );
            assert!(scale.explicit_settings(&settings).is_some());
        }
    }

    #[test]
    fn logarithmic_auto_bounds_clipping_and_nonpositive_gaps_are_validated() {
        let s = ValueScale::new(
            [2., 500., 0., -1.].into_iter(),
            &ChartScale {
                minimum: None,
                maximum: None,
                log_base: Some(10.),
            },
        )
        .unwrap();
        assert_eq!(s.bounded(1.), 0.);
        assert_eq!(s.bounded(1000.), 1.);
        assert!(!s.accepts(0.) && !s.accepts(-1.));
        assert!(s.clip_segment([0., 0.], [1., 10.]).is_none());
        let segment = s.clip_segment([0., 0.01], [1., 100.]).unwrap();
        assert!((segment[0][0] - 0.5).abs() < 1e-12);
        assert_eq!(segment[0][1], 0.);
        assert!((segment[1][1] - 2. / 3.).abs() < 1e-6);
        for base in [1., 1001., f64::NAN, f64::INFINITY] {
            assert!(
                ChartScale {
                    minimum: None,
                    maximum: None,
                    log_base: Some(base)
                }
                .validate()
                .is_err()
            );
        }
        for min in [0., -1.] {
            assert!(
                ChartScale {
                    minimum: Some(min),
                    maximum: Some(10.),
                    log_base: Some(10.)
                }
                .validate()
                .is_err()
            );
        }
    }
    #[test]
    fn normalized_scales_handle_extremes_and_one_automatic_endpoint() {
        for n in [f64::MAX, 1e300, 1e-300, f64::from_bits(1)] {
            let s = LinearScale::new(
                [-n, n].into_iter(),
                &ChartScale {
                    minimum: Some(-n),
                    maximum: Some(n),
                    log_base: None,
                },
            )
            .unwrap();
            assert_eq!(s.bounded(-n), 0.);
            assert_eq!(s.bounded(n), 1.);
            assert_eq!(s.bounded(0.), 0.5);
        }
        let s = LinearScale::new(
            [0.].into_iter(),
            &ChartScale {
                minimum: Some(100.),
                maximum: None,
                log_base: None,
            },
        )
        .unwrap();
        assert_eq!(s.bounded(100.), 0.);
        assert!(s.bounded(105.) > 0. && s.bounded(105.) < 1.);
        let s = LinearScale::new(
            [0.].into_iter(),
            &ChartScale {
                minimum: None,
                maximum: Some(-100.),
                log_base: None,
            },
        )
        .unwrap();
        assert_eq!(s.bounded(-100.), 1.);
        assert!(s.bounded(-105.) > 0. && s.bounded(-105.) < 1.);
    }
    #[test]
    fn invalid_bounds_are_rejected_and_lines_are_clipped_before_f32_conversion() {
        for (a, b) in [(1., 1.), (2., 1.), (f64::NAN, 5.), (0., f64::INFINITY)] {
            assert!(
                ChartScale {
                    minimum: Some(a),
                    maximum: Some(b),
                    log_base: None,
                }
                .validate()
                .is_err()
            );
        }
        let unit = LinearScale::new([0., 1.].into_iter(), &ChartScale::default()).unwrap();
        let segment = unit.clip_segment([0., -1.], [1., 2.]).unwrap();
        assert!((segment[0][0] - 1. / 3.).abs() < 1e-14 && (segment[1][0] - 2. / 3.).abs() < 1e-14);
        assert_eq!([segment[0][1], segment[1][1]], [0., 1.]);
        assert!(unit.clip_segment([0., 2.], [1., 3.]).is_none());
        let line = unit.clip_segment([0., -f64::MAX], [1., f64::MAX]).unwrap();
        assert!(
            line.iter()
                .flatten()
                .all(|v| v.is_finite() && (0. ..=1.).contains(v))
        );
        let s = LinearScale::new(
            [1e300].into_iter(),
            &ChartScale {
                minimum: Some(1e-300),
                maximum: Some(2e-300),
                log_base: None,
            },
        )
        .unwrap();
        assert_eq!(s.bounded(1e300), 1.);
        let segment = s.clip_segment([0., -1e300], [1., 2e300]).unwrap();
        assert!((segment[0][0] - 1. / 3.).abs() < 1e-14);
        assert_eq!([segment[0][1], segment[1][1]], [0., 1.]);
    }
}
