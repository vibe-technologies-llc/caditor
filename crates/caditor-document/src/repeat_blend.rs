use std::collections::{BTreeMap, BTreeSet};

use caditor_kernel::{
    BlendError, BlendShape, EdgeId, EdgeName, EdgeNaming, EdgeReference, FaceCopy, FaceName,
    FaceOrigin, ReferenceError, Solid, VertexName, blend_copy,
};

use crate::{
    blend::{BlendKind, BlendRecipe, BlendedEdge},
    document::FeatureId,
    failure::Cause,
    pattern::Instance,
    recompute::{CancelToken, Failure, FeatureError, FixTarget},
};

pub(crate) struct CopiedNames {
    pub(crate) pattern: u64,
    tools: BTreeSet<u64>,
    blends: BTreeSet<u64>,
    renamed: BTreeMap<(Instance, FaceName), FaceName>,
}

pub(crate) enum Followed {
    Copied(FaceName),
    Kept,
    Lost,
}

#[derive(Debug)]
pub(crate) enum CopyBlendError {
    Cancelled,
    NoRepeatedEdge,
    Missing { copy: Instance, edges: usize },
    Ambiguous { copy: Instance },
    Blend { copy: Instance, error: BlendError },
}

impl CopiedNames {
    pub(crate) fn new(pattern: FeatureId) -> Self {
        Self {
            pattern: pattern.raw(),
            tools: BTreeSet::new(),
            blends: BTreeSet::new(),
            renamed: BTreeMap::new(),
        }
    }

    pub(crate) fn copying_tools_of(&mut self, feature: FeatureId) {
        self.tools.insert(feature.raw());
    }

    fn made_by_repeated(&self, origin: Option<FaceOrigin>) -> Option<u64> {
        let feature = origin.filter(|origin| origin.copy().is_none())?.feature();
        (self.tools.contains(&feature) || self.blends.contains(&feature)).then_some(feature)
    }

    pub(crate) fn follow(
        &self,
        copy: Instance,
        name: FaceName,
        origin: Option<FaceOrigin>,
    ) -> Followed {
        if let Some(renamed) = self.renamed.get(&(copy, name)) {
            return Followed::Copied(*renamed);
        }
        match self.made_by_repeated(origin) {
            Some(feature) if self.tools.contains(&feature) => {
                Followed::Copied(FaceName::pattern(self.pattern, copy, name))
            }

            Some(_) => Followed::Lost,
            None => Followed::Kept,
        }
    }

    fn is_repeated(&self, edge: &BlendedEdge) -> bool {
        edge.reference
            .origins()
            .iter()
            .any(|origin| self.made_by_repeated(*origin).is_some())
    }

    fn copied_reference(&self, copy: Instance, edge: &BlendedEdge) -> Option<EdgeReference> {
        let faces = edge.reference.faces();
        let origins = edge.reference.origins();
        let mut copied = [FaceName::NONE; 2];

        for ((name, origin), slot) in faces.iter().zip(origins).zip(&mut copied) {
            *slot = match self.follow(copy, *name, origin) {
                Followed::Copied(renamed) => renamed,
                Followed::Kept => *name,
                Followed::Lost => return None,
            };
        }

        let [first, second] = copied;
        let [start, end] = &edge.ends;
        Some(EdgeReference::new(
            EdgeName::between(first, second),
            copied,
            [
                self.copied_vertex(copy, start),
                self.copied_vertex(copy, end),
            ],
        ))
    }

    fn copied_vertex(
        &self,
        copy: Instance,
        around: &BTreeMap<FaceName, Option<FaceOrigin>>,
    ) -> VertexName {
        VertexName::of_faces(around.iter().map(|(name, origin)| {
            match self.follow(copy, *name, *origin) {
                Followed::Copied(renamed) => renamed,
                Followed::Kept | Followed::Lost => *name,
            }
        }))
    }

    fn corner_names(
        &self,
        copy: Instance,
        blend: FeatureId,
        edges: &[&BlendedEdge],
    ) -> Vec<((Instance, FaceName), FaceName)> {
        edges
            .iter()
            .flat_map(|edge| &edge.ends)
            .map(|around| {
                let original = VertexName::of_faces(around.keys().copied());
                (
                    (copy, FaceName::corner(blend.raw(), original)),
                    FaceName::corner(self.pattern, self.copied_vertex(copy, around)),
                )
            })
            .collect()
    }

    pub(crate) fn blend(
        &mut self,
        body: Solid,
        recipe: &BlendRecipe,
        copies: &[Instance],
        cancel: &CancelToken,
    ) -> Result<Solid, CopyBlendError> {
        let repeated: Vec<&BlendedEdge> = recipe
            .edges
            .iter()
            .filter(|edge| self.is_repeated(edge))
            .collect();

        if repeated.is_empty() {
            return Err(CopyBlendError::NoRepeatedEdge);
        }

        let mut body = body;
        let mut renamed = Vec::new();

        for &copy in copies {
            if cancel.is_cancelled() {
                return Err(CopyBlendError::Cancelled);
            }

            let naming = EdgeNaming::new(&body);
            let mut found: Vec<(EdgeName, EdgeId)> = Vec::new();
            let mut missing = 0;

            for edge in &repeated {
                let resolved = self
                    .copied_reference(copy, edge)
                    .map(|reference| reference.resolve_by_names_in(&naming));
                match resolved {
                    Some(Ok(id)) => found.push((edge.reference.name(), id)),

                    Some(Err(ReferenceError::Ambiguous(_))) => {
                        return Err(CopyBlendError::Ambiguous { copy });
                    }

                    None | Some(Err(ReferenceError::Missing)) => missing += 1,
                }
            }

            if found.is_empty() {
                continue;
            }

            if missing > 0 {
                return Err(CopyBlendError::Missing {
                    copy,
                    edges: missing,
                });
            }

            let mut edges: Vec<EdgeId> = found.iter().map(|(_, id)| *id).collect();

            edges.sort_unstable();
            edges.dedup();

            let made = FaceCopy {
                pattern: self.pattern,
                index: copy,
            };
            let blended = blend_copy(&body, &edges, recipe.shape, made, recipe.feature.raw())
                .map_err(|error| match error {
                    BlendError::Cancelled(_) => CopyBlendError::Cancelled,
                    error => CopyBlendError::Blend { copy, error },
                })?;

            renamed.extend(self.corner_names(copy, recipe.feature, &repeated));

            for (original, id) in found {
                if let Some(edge) = body.edge(id) {
                    renamed.push((
                        (copy, FaceName::blend(recipe.feature.raw(), original)),
                        FaceName::blend(self.pattern, edge.name()),
                    ));
                }
            }

            body = blended;
        }

        self.renamed.extend(renamed);
        self.blends.insert(recipe.feature.raw());
        Ok(body)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Repeater {
    Pattern,
    Mirror,
}

impl Repeater {
    pub(crate) fn feature(self) -> &'static str {
        match self {
            Self::Pattern => "pattern",
            Self::Mirror => "mirror",
        }
    }

    pub(crate) fn repeats(self) -> &'static str {
        match self {
            Self::Pattern => "repeats",
            Self::Mirror => "mirrors",
        }
    }

    pub(crate) fn places(self) -> &'static str {
        match self {
            Self::Pattern => "repeats it on",
            Self::Mirror => "reflects it on",
        }
    }

    pub(crate) fn repeated(self) -> &'static str {
        match self {
            Self::Pattern => "repeated",
            Self::Mirror => "mirrored",
        }
    }

    pub(crate) fn verb(self) -> &'static str {
        self.feature()
    }

    pub(crate) fn copies(self) -> &'static str {
        match self {
            Self::Pattern => "the copies",
            Self::Mirror => "the mirror image",
        }
    }

    pub(crate) fn clear(self) -> &'static str {
        match self {
            Self::Pattern => "Change the spacing or the angle so",
            Self::Mirror => "Move the plane so",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Repeat<'a> {
    pub feature: FeatureId,
    pub repeater: Repeater,
    pub copy: &'a dyn Fn(Instance) -> String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlendWhy {
    TooLarge,
    Differs,
    Unbuilt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShellWhy {
    TooThick,
    Overhang,
    Unbuilt,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RepeatCause {
    SeedUnavailable {
        repeater: Repeater,
        name: String,
    },
    SeedOtherBody {
        repeater: Repeater,
        name: String,
    },
    SeedShellLate {
        repeater: Repeater,
        name: String,
        after: String,
    },
    SeedNeither {
        repeater: Repeater,
        name: String,
    },
    BlendNoEdge {
        repeater: Repeater,
        blend: String,
        kind: BlendKind,
    },
    BlendMissing {
        repeater: Repeater,
        blend: String,
        copy: String,
        edges: usize,
    },
    BlendAmbiguous {
        repeater: Repeater,
        blend: String,
        copy: String,
    },
    BlendFailed {
        repeater: Repeater,
        blend: String,
        copy: String,
        kind: BlendKind,
        why: BlendWhy,
    },
    ShellOpeningLost {
        repeater: Repeater,
        shell: String,
    },
    ShellMissing {
        repeater: Repeater,
        shell: String,
        copy: String,
    },
    ShellFailed {
        repeater: Repeater,
        shell: String,
        why: ShellWhy,
    },
    CopyEnd {
        repeater: Repeater,
        name: String,
        copy: String,
        cause: Box<Cause>,
    },
    CopyUnnamed,
}

impl RepeatCause {
    pub(crate) fn reason(&self) -> String {
        match self {
            Self::SeedUnavailable { repeater, name } => format!(
                "It {} {name}, whose shape is not available.",
                repeater.repeats()
            ),
            Self::SeedOtherBody { repeater, name } => format!(
                "{name} changes another body than the one this {} {}.",
                repeater.feature(),
                repeater.places()
            ),
            Self::SeedShellLate {
                repeater,
                name,
                after,
            } => format!(
                "{after} changes the body after {name}, so this {} cannot hollow its copies \
                 with {name}.",
                repeater.feature()
            ),
            Self::SeedNeither { repeater, name } => format!(
                "{name} neither adds to nor removes from a body, so it cannot be {}.",
                repeater.repeated()
            ),
            Self::BlendNoEdge {
                repeater,
                blend,
                kind,
            } => format!(
                "{blend} blends no edge of the features this {} {}, so its {} has nothing to \
                 follow on the copies.",
                repeater.feature(),
                repeater.repeats(),
                kind.noun()
            ),

            Self::BlendMissing {
                repeater,
                blend,
                copy,
                edges,
            } => {
                let several = if *edges == 1 {
                    "an edge".to_owned()
                } else {
                    format!("{edges} edges")
                };
                format!(
                    "{blend} could not be {} on {copy}: {several} it blends on the original \
                     have no match there, as the copy meets the body differently.",
                    repeater.repeated()
                )
            }

            Self::BlendAmbiguous {
                repeater,
                blend,
                copy,
            } => format!(
                "{blend} could not be {} on {copy}: an edge it blends matches several edges \
                 there.",
                repeater.repeated()
            ),

            Self::BlendFailed {
                repeater,
                blend,
                copy,
                kind,
                why,
            } => {
                let why = match why {
                    BlendWhy::TooLarge => {
                        format!("the {} is too large for the faces there", kind.size_name())
                    }

                    BlendWhy::Differs => {
                        "the faces around its edges there differ from the original's".to_owned()
                    }

                    BlendWhy::Unbuilt => format!("the {} could not be built there", kind.noun()),
                };
                format!(
                    "{blend} could not be {} on {copy}: {why}.",
                    repeater.repeated()
                )
            }

            Self::ShellOpeningLost { repeater, shell } => format!(
                "{shell} could not be {}: a face it opens is no longer part of the body once \
                 {} are added.",
                repeater.repeated(),
                repeater.copies()
            ),
            Self::ShellMissing {
                repeater,
                shell,
                copy,
            } => format!(
                "{shell} could not be {} on {copy}: a face it opens on the original has no \
                 match there, as the copy meets the body differently.",
                repeater.repeated()
            ),

            Self::ShellFailed {
                repeater,
                shell,
                why,
            } => {
                let copies = repeater.copies();
                let why = match why {
                    ShellWhy::TooThick => {
                        format!("the walls are too thick for the body with {copies}")
                    }

                    ShellWhy::Overhang => {
                        "a face leans over an opening, so its wall would be cut thin".to_owned()
                    }

                    ShellWhy::Unbuilt => format!("the walls could not be built with {copies}"),
                };
                format!("{shell} could not hollow {copies}: {why}.")
            }

            Self::CopyEnd {
                repeater,
                name,
                copy,
                cause,
            } => format!(
                "{name} could not be {} on {copy}, where its end is found again on the body. {}",
                repeater.repeated(),
                cause.reason()
            ),
            Self::CopyUnnamed => "The copy's faces could not be named.".to_owned(),
        }
    }

    pub(crate) fn remedy(&self) -> String {
        match self {
            Self::SeedUnavailable { repeater, name } => format!(
                "Fix {name} first, or leave it out of the {}.",
                repeater.feature()
            ),
            Self::SeedOtherBody { repeater, .. } => format!(
                "Leave it out of the {}, or {} the body it changes.",
                repeater.feature(),
                repeater.verb()
            ),
            Self::SeedShellLate { repeater, name, .. } => format!(
                "Move this {} right below {name}, or leave {name} out of it.",
                repeater.feature()
            ),
            Self::SeedNeither { repeater, .. } => format!(
                "Leave it out of the {}, or {} the whole body.",
                repeater.feature(),
                repeater.verb()
            ),
            Self::BlendNoEdge {
                repeater, blend, ..
            } => format!(
                "Also {} the feature whose edges {blend} blends, {}.",
                repeater.verb(),
                Self::leave_out(*repeater, blend)
            ),
            Self::BlendMissing {
                repeater,
                blend,
                copy,
                ..
            }
            | Self::BlendAmbiguous {
                repeater,
                blend,
                copy,
            }
            | Self::BlendFailed {
                repeater,
                blend,
                copy,
                ..
            } => format!(
                "{} {copy} stands clear of other features, {}.",
                repeater.clear(),
                Self::leave_out(*repeater, blend)
            ),
            Self::ShellOpeningLost { repeater, shell } => format!(
                "{} the faces {shell} opens are not covered by {}, {}.",
                repeater.clear(),
                repeater.copies(),
                Self::leave_out(*repeater, shell)
            ),
            Self::ShellMissing {
                repeater,
                shell,
                copy,
            } => format!(
                "{} {copy} stands clear of other features, {}.",
                repeater.clear(),
                Self::leave_out(*repeater, shell)
            ),
            Self::ShellFailed {
                repeater, shell, ..
            } => format!(
                "{} there is room for the walls around {}, {}.",
                repeater.clear(),
                repeater.copies(),
                Self::leave_out(*repeater, shell)
            ),
            Self::CopyEnd {
                repeater,
                name,
                copy,
                ..
            } => match repeater {
                Repeater::Pattern => format!(
                    "{} {copy} meets the body as the original does, leave {copy} out, {}.",
                    repeater.clear(),
                    Self::leave_out(*repeater, name)
                ),
                Repeater::Mirror => format!(
                    "{} {copy} meets the body as the original does, {}.",
                    repeater.clear(),
                    Self::leave_out(*repeater, name)
                ),
            },

            Self::CopyUnnamed => {
                "Change the spacing or the plane slightly and try again.".to_owned()
            }
        }
    }

    fn leave_out(repeater: Repeater, feature: &str) -> String {
        format!("or leave {feature} out of the {}", repeater.feature())
    }
}

impl From<RepeatCause> for Cause {
    fn from(cause: RepeatCause) -> Self {
        Self::Repeat(cause)
    }
}

fn kind(shape: BlendShape) -> BlendKind {
    match shape {
        BlendShape::Fillet { .. } => BlendKind::Fillet,
        BlendShape::Chamfer { .. }
        | BlendShape::TwoDistanceChamfer { .. }
        | BlendShape::AngledChamfer { .. } => BlendKind::Chamfer,
    }
}

pub(crate) fn failure(
    error: &CopyBlendError,
    recipe: &BlendRecipe,
    repeat: &Repeat<'_>,
    blend: &str,
) -> Failure {
    let Repeat {
        feature,
        repeater,
        copy,
    } = *repeat;
    let named = blend.to_owned();
    let kind = kind(recipe.shape);

    let cause = match error {
        CopyBlendError::Cancelled => return Failure::Cancelled,
        CopyBlendError::NoRepeatedEdge => RepeatCause::BlendNoEdge {
            repeater,
            blend: named,
            kind,
        },
        CopyBlendError::Missing { copy: at, edges } => RepeatCause::BlendMissing {
            repeater,
            blend: named,
            copy: copy(*at),
            edges: *edges,
        },
        CopyBlendError::Ambiguous { copy: at } => RepeatCause::BlendAmbiguous {
            repeater,
            blend: named,
            copy: copy(*at),
        },

        CopyBlendError::Blend { copy: at, error } => {
            let place = copy(*at);
            let why = match error {
                BlendError::TooLarge(_) => BlendWhy::TooLarge,
                BlendError::Unsupported(_) | BlendError::UnsupportedEnd { .. } => BlendWhy::Differs,

                error => {
                    log::warn!("{blend} could not be repeated on {place}: {error}");
                    BlendWhy::Unbuilt
                }
            };
            RepeatCause::BlendFailed {
                repeater,
                blend: named,
                copy: place,
                kind,
                why,
            }
        }
    };
    Failure::from(FeatureError::new(cause).fixing(FixTarget::Feature(feature)))
}
