use crate::{drawings::Drawing, edit::EditError};

pub const MAX_REVISIONS: usize = 20;
pub const MAX_REVISION_MARK_CHARS: usize = 20;
pub const MAX_REVISION_DATE_CHARS: usize = 40;
pub const MAX_REVISION_DESCRIPTION_CHARS: usize = 200;
pub const MAX_REVISION_APPROVAL_CHARS: usize = 60;
const FIRST_MARK: &str = "A";

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum RevisionField {
    Mark,
    Description,
    Date,
    Approved,
}

impl RevisionField {
    pub const ALL: [Self; 4] = [Self::Mark, Self::Description, Self::Date, Self::Approved];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mark => "Revision",
            Self::Description => "Description",
            Self::Date => "Date",
            Self::Approved => "Approved by",
        }
    }

    pub fn caption(self) -> &'static str {
        match self {
            Self::Mark => "Rev.",
            Self::Description => "Description",
            Self::Date => "Date",
            Self::Approved => "Approved",
        }
    }

    pub fn in_sentence(self) -> &'static str {
        match self {
            Self::Mark => "mark",
            Self::Description => "description",
            Self::Date => "date",
            Self::Approved => "approver",
        }
    }

    pub fn max_chars(self) -> usize {
        match self {
            Self::Mark => MAX_REVISION_MARK_CHARS,
            Self::Description => MAX_REVISION_DESCRIPTION_CHARS,
            Self::Date => MAX_REVISION_DATE_CHARS,
            Self::Approved => MAX_REVISION_APPROVAL_CHARS,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawingRevision {
    pub mark: String,
    pub description: String,
    pub date: String,
    pub approved: String,
}

pub fn revision_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl DrawingRevision {
    pub fn get(&self, field: RevisionField) -> &str {
        match field {
            RevisionField::Mark => &self.mark,
            RevisionField::Description => &self.description,
            RevisionField::Date => &self.date,
            RevisionField::Approved => &self.approved,
        }
    }

    pub fn get_mut(&mut self, field: RevisionField) -> &mut String {
        match field {
            RevisionField::Mark => &mut self.mark,
            RevisionField::Description => &mut self.description,
            RevisionField::Date => &mut self.date,
            RevisionField::Approved => &mut self.approved,
        }
    }

    #[must_use]
    pub fn normalized(mut self) -> Self {
        for field in RevisionField::ALL {
            let text = self.get_mut(field);

            *text = revision_text(text);
        }
        self
    }

    pub fn too_long(&self) -> Option<(RevisionField, usize)> {
        RevisionField::ALL.into_iter().find_map(|field| {
            let length = self.get(field).chars().count();
            (length > field.max_chars()).then_some((field, length))
        })
    }

    pub fn heap_size(&self) -> usize {
        RevisionField::ALL
            .into_iter()
            .map(|field| self.get(field).len())
            .sum()
    }
}

fn following_letters(mark: &str) -> Option<String> {
    if mark.is_empty() || !mark.chars().all(|letter| letter.is_ascii_alphabetic()) {
        return None;
    }

    let mut letters: Vec<char> = mark.chars().collect();

    for letter in letters.iter_mut().rev() {
        match *letter {
            'z' => *letter = 'a',
            'Z' => *letter = 'A',

            other => {
                *letter = char::from(u8::try_from(other).ok()?.saturating_add(1));
                return Some(letters.into_iter().collect());
            }
        }
    }

    let first = if mark.starts_with(|letter: char| letter.is_ascii_lowercase()) {
        'a'
    } else {
        'A'
    };
    Some(std::iter::once(first).chain(letters).collect())
}

fn following_number(mark: &str) -> Option<String> {
    let number: u64 = mark
        .chars()
        .all(|digit| digit.is_ascii_digit())
        .then(|| mark.parse().ok())??;
    let width = mark.len();

    Some(format!("{:0width$}", number.checked_add(1)?))
}

pub fn next_revision_mark(revisions: &[DrawingRevision]) -> String {
    let Some(newest) = revisions.last() else {
        return FIRST_MARK.to_owned();
    };
    following_letters(&newest.mark)
        .or_else(|| following_number(&newest.mark))
        .filter(|mark| mark.chars().count() <= MAX_REVISION_MARK_CHARS)
        .unwrap_or_else(|| revisions.len().saturating_add(1).to_string())
}

impl Drawing {
    pub fn newest_revision(&self) -> Option<&DrawingRevision> {
        self.revisions.last()
    }

    pub fn new_revision(&self, date: String) -> DrawingRevision {
        DrawingRevision {
            mark: next_revision_mark(&self.revisions),
            date,
            ..DrawingRevision::default()
        }
    }

    #[must_use]
    pub(crate) fn with_revisions_tidied(mut self) -> Self {
        self.revisions = self
            .revisions
            .into_iter()
            .map(DrawingRevision::normalized)
            .collect();
        self
    }

    pub(crate) fn checked_revisions(&self) -> Result<(), EditError> {
        if self.revisions.len() > MAX_REVISIONS {
            return Err(EditError::DrawingTooManyRevisions {
                name: self.name.clone(),
                revisions: self.revisions.len(),
            });
        }

        for revision in &self.revisions {
            if revision.mark.is_empty() {
                return Err(EditError::RevisionMarkEmpty);
            }

            if let Some((field, length)) = revision.too_long() {
                return Err(EditError::RevisionTooLong { field, length });
            }
        }
        Ok(())
    }
}
