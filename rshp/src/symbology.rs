use std::{collections::BTreeMap, path::PathBuf};

use gpui_kit::{Hsla, rgb};

use crate::{AttributeValue, Feature};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Color {
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    pub fn hex(self) -> u32 {
        ((self.red as u32) << 16) | ((self.green as u32) << 8) | self.blue as u32
    }

    pub fn gpui(self, alpha: f32) -> Hsla {
        let color: Hsla = rgb(self.hex()).into();
        color.alpha(alpha.clamp(0.0, 1.0))
    }
}

pub trait ScaleOutput: Clone {
    fn interpolate(&self, other: &Self, fraction: f64) -> Self;
}

impl ScaleOutput for f32 {
    fn interpolate(&self, other: &Self, fraction: f64) -> Self {
        (*self as f64 + (*other as f64 - *self as f64) * fraction) as f32
    }
}

impl ScaleOutput for Color {
    fn interpolate(&self, other: &Self, fraction: f64) -> Self {
        let channel = |left: u8, right: u8| {
            (left as f64 + (right as f64 - left as f64) * fraction)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Self {
            red: channel(self.red, other.red),
            green: channel(self.green, other.green),
            blue: channel(self.blue, other.blue),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MappingMethod {
    Constant,
    Continuous,
    Classified,
    Discrete,
}

impl MappingMethod {
    pub const ALL: [Self; 4] = [
        Self::Constant,
        Self::Continuous,
        Self::Classified,
        Self::Discrete,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Constant => "Constant",
            Self::Continuous => "Continuous",
            Self::Classified => "Classified",
            Self::Discrete => "Discrete",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Scale<T> {
    Continuous {
        attribute: String,
        domain: [f64; 2],
        range: [T; 2],
        curve: Vec<(f64, f64)>,
    },
    Classified {
        attribute: String,
        breaks: Vec<f64>,
        values: Vec<T>,
        otherwise: Option<T>,
    },
    Discrete {
        attribute: String,
        values: BTreeMap<String, T>,
        otherwise: Option<T>,
    },
}

impl<T: ScaleOutput> Scale<T> {
    pub fn continuous(attribute: impl Into<String>, domain: [f64; 2], range: [T; 2]) -> Self {
        Self::Continuous {
            attribute: attribute.into(),
            domain,
            range,
            curve: vec![(0.0, 0.0), (1.0, 1.0)],
        }
    }

    pub fn continuous_with_curve(
        attribute: impl Into<String>,
        domain: [f64; 2],
        range: [T; 2],
        curve: Vec<(f64, f64)>,
    ) -> Self {
        Self::Continuous {
            attribute: attribute.into(),
            domain,
            range,
            curve,
        }
    }

    pub fn classified(
        attribute: impl Into<String>,
        breaks: Vec<f64>,
        values: Vec<T>,
        otherwise: Option<T>,
    ) -> Self {
        Self::Classified {
            attribute: attribute.into(),
            breaks,
            values,
            otherwise,
        }
    }

    pub fn discrete(
        attribute: impl Into<String>,
        values: BTreeMap<String, T>,
        otherwise: Option<T>,
    ) -> Self {
        Self::Discrete {
            attribute: attribute.into(),
            values,
            otherwise,
        }
    }

    pub fn attribute(&self) -> &str {
        match self {
            Self::Continuous { attribute, .. }
            | Self::Classified { attribute, .. }
            | Self::Discrete { attribute, .. } => attribute,
        }
    }

    pub fn evaluate(&self, feature: &Feature) -> Option<T> {
        match self {
            Self::Continuous {
                attribute,
                domain,
                range,
                curve,
            } => {
                let value = numeric_attribute(feature, attribute)?;
                let fraction = if domain[0] == domain[1] {
                    0.0
                } else {
                    ((value - domain[0]) / (domain[1] - domain[0])).clamp(0.0, 1.0)
                };
                Some(range[0].interpolate(&range[1], evaluate_curve(curve, fraction)))
            }
            Self::Classified {
                attribute,
                breaks,
                values,
                otherwise,
            } => {
                let value = numeric_attribute(feature, attribute)?;
                if breaks.len() < 2 || values.len() != breaks.len() - 1 {
                    return otherwise.clone();
                }
                breaks
                    .windows(2)
                    .enumerate()
                    .find(|(index, window)| {
                        value >= window[0]
                            && (value < window[1]
                                || (*index == values.len() - 1 && value <= window[1]))
                    })
                    .map(|(index, _)| values[index].clone())
                    .or_else(|| otherwise.clone())
            }
            Self::Discrete {
                attribute,
                values,
                otherwise,
            } => {
                let value = feature
                    .attributes
                    .iter()
                    .find(|attribute_value| attribute_value.name == *attribute)?;
                values
                    .get(&value.value.to_string())
                    .cloned()
                    .or_else(|| otherwise.clone())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SymbolValue<T> {
    Constant(T),
    Mapped(Scale<T>),
}

impl<T: ScaleOutput> SymbolValue<T> {
    pub fn evaluate(&self, feature: &Feature, fallback: T) -> T {
        match self {
            Self::Constant(value) => value.clone(),
            Self::Mapped(scale) => scale.evaluate(feature).unwrap_or(fallback),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PointShape {
    Circle,
    Square,
    Triangle,
    Diamond,
    Cross,
    Plus,
    Star,
    Image(PathBuf),
}

impl ScaleOutput for PointShape {
    fn interpolate(&self, other: &Self, fraction: f64) -> Self {
        if fraction < 0.5 {
            self.clone()
        } else {
            other.clone()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineType {
    Solid,
    Dashed,
    Dotted,
    DotDash,
    LongDash,
    TwoDash,
}

impl ScaleOutput for LineType {
    fn interpolate(&self, other: &Self, fraction: f64) -> Self {
        if fraction < 0.5 { *self } else { *other }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineJoin {
    Round,
    Bevel,
    Miter,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineEnd {
    Round,
    Butt,
    Square,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FillPattern {
    None,
    Hatch,
    CrossHatch,
    Dots,
}

impl ScaleOutput for FillPattern {
    fn interpolate(&self, other: &Self, fraction: f64) -> Self {
        if fraction < 0.5 { *self } else { *other }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointSymbology {
    pub size: SymbolValue<f32>,
    pub fill: SymbolValue<Color>,
    pub col: SymbolValue<Color>,
    pub shape: SymbolValue<PointShape>,
    pub lwd: SymbolValue<f32>,
    pub lty: SymbolValue<LineType>,
    pub fill_alpha: SymbolValue<f32>,
    pub col_alpha: SymbolValue<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineSymbology {
    pub col: SymbolValue<Color>,
    pub lwd: SymbolValue<f32>,
    pub lty: SymbolValue<LineType>,
    pub col_alpha: SymbolValue<f32>,
    pub linejoin: LineJoin,
    pub lineend: LineEnd,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PolygonSymbology {
    pub fill: SymbolValue<Color>,
    pub col: SymbolValue<Color>,
    pub lwd: SymbolValue<f32>,
    pub lty: SymbolValue<LineType>,
    pub fill_alpha: SymbolValue<f32>,
    pub col_alpha: SymbolValue<f32>,
    pub pattern: SymbolValue<FillPattern>,
    pub pattern_col: SymbolValue<Color>,
    pub pattern_size: SymbolValue<f32>,
    pub pattern_density: SymbolValue<f32>,
    pub linejoin: LineJoin,
    pub lineend: LineEnd,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerSymbology {
    pub points: PointSymbology,
    pub lines: LineSymbology,
    pub polygons: PolygonSymbology,
}

impl LayerSymbology {
    pub fn new(color: Color) -> Self {
        Self {
            points: PointSymbology {
                size: SymbolValue::Constant(8.0),
                fill: SymbolValue::Constant(color),
                col: SymbolValue::Constant(color),
                shape: SymbolValue::Constant(PointShape::Circle),
                lwd: SymbolValue::Constant(1.0),
                lty: SymbolValue::Constant(LineType::Solid),
                fill_alpha: SymbolValue::Constant(1.0),
                col_alpha: SymbolValue::Constant(1.0),
            },
            lines: LineSymbology {
                col: SymbolValue::Constant(color),
                lwd: SymbolValue::Constant(2.0),
                lty: SymbolValue::Constant(LineType::Solid),
                col_alpha: SymbolValue::Constant(1.0),
                linejoin: LineJoin::Round,
                lineend: LineEnd::Round,
            },
            polygons: PolygonSymbology {
                fill: SymbolValue::Constant(color),
                col: SymbolValue::Constant(color),
                lwd: SymbolValue::Constant(1.5),
                lty: SymbolValue::Constant(LineType::Solid),
                fill_alpha: SymbolValue::Constant(0.4),
                col_alpha: SymbolValue::Constant(1.0),
                pattern: SymbolValue::Constant(FillPattern::None),
                pattern_col: SymbolValue::Constant(color),
                pattern_size: SymbolValue::Constant(1.0),
                pattern_density: SymbolValue::Constant(0.5),
                linejoin: LineJoin::Round,
                lineend: LineEnd::Round,
            },
        }
    }
}

fn evaluate_curve(curve: &[(f64, f64)], value: f64) -> f64 {
    let Some(first) = curve.first() else {
        return value.clamp(0.0, 1.0);
    };
    if value <= first.0 {
        return first.1.clamp(0.0, 1.0);
    }
    for window in curve.windows(2) {
        let (left, right) = (window[0], window[1]);
        if value <= right.0 {
            if right.0 <= left.0 {
                return right.1.clamp(0.0, 1.0);
            }
            let fraction = (value - left.0) / (right.0 - left.0);
            return (left.1 + (right.1 - left.1) * fraction).clamp(0.0, 1.0);
        }
    }
    curve.last().unwrap().1.clamp(0.0, 1.0)
}

fn numeric_attribute(feature: &Feature, name: &str) -> Option<f64> {
    let attribute = feature
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)?;
    match attribute.value {
        AttributeValue::Integer(value) => Some(value as f64),
        AttributeValue::Real(value) => Some(value),
        AttributeValue::Text(ref value) => value.parse().ok(),
        AttributeValue::Null => None,
    }
}
