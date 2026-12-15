use std::sync::Arc;

use caditor_kernel::interruptible;

use crate::{
    import::xml::{Budget, MAX_ATTRIBUTES, MAX_DEPTH, XmlError, parse},
    tally,
};

pub(super) const NO_LIMIT: Budget = Budget {
    elements: usize::MAX,
    attributes: usize::MAX,
};
const BTREE_NODE_KEYS: usize = 11;
const BTREE_FANOUT: usize = 6;

fn nested(levels: usize) -> String {
    format!("{}{}", "<g>".repeat(levels), "</g>".repeat(levels))
}

#[test]
fn a_hundred_thousand_distinct_namespaces_are_interned_without_scanning_them_all() {
    let siblings = 100_000;
    let mut text = String::from("<root>");

    for sibling in 0..siblings {
        text.push_str(&format!("<p:a xmlns:p=\"urn:namespace:{sibling}\"/>"));
    }

    text.push_str("</root>");

    let (tree, comparisons) = tally::measure(|| parse(&text, NO_LIMIT).unwrap());

    let last = tree.nodes().last().unwrap();

    assert_eq!(last.namespace(), Some("urn:namespace:99999"));
    assert_eq!(tree.nodes().count(), siblings + 1);

    let tree_height = siblings.ilog(BTREE_FANOUT) as usize + 2;
    let searches_per_declaration = 2;

    assert!(comparisons <= siblings * searches_per_declaration * BTREE_NODE_KEYS * tree_height);
}

#[test]
fn a_prefix_means_the_innermost_declaration_and_the_outer_one_again_after_it_closes() {
    let tree = parse(
        r#"<r xmlns:p="urn:outer"><x xmlns:p="urn:inner"><p:y/></x><p:z/><w xmlns:p=""><v/></w></r>"#,
        NO_LIMIT,
    )
    .unwrap();

    let named = |name: &str| tree.nodes().find(|node| node.name() == name).unwrap();

    assert_eq!(named("y").namespace(), Some("urn:inner"));
    assert_eq!(named("z").namespace(), Some("urn:outer"));
    assert_eq!(named("v").namespace(), None);
    assert_eq!(tree.damaged_at, None);
}

#[test]
fn a_prefix_is_undeclared_again_once_its_element_closes() {
    let tree = parse(r#"<r><x xmlns:p="urn:inner"/><p:y/></r>"#, NO_LIMIT).unwrap();

    assert_eq!(tree.damaged_at, Some(1));
    assert_eq!(tree.nodes().count(), 2);
}

#[test]
fn nesting_up_to_the_limit_is_read_and_one_level_more_is_refused() {
    assert!(parse(&nested(MAX_DEPTH), NO_LIMIT).is_ok());
    assert_eq!(
        parse(&nested(MAX_DEPTH + 1), NO_LIMIT).map(|_| ()),
        Err(XmlError::TooDeep)
    );
}

#[test]
fn attributes_up_to_the_limit_are_read_and_one_more_is_refused() {
    let tag = |attributes: usize| {
        let list: String = (0..attributes)
            .map(|attribute| format!(" a{attribute}=\"1\""))
            .collect();
        format!("<r{list}/>")
    };

    let at_the_limit = tag(MAX_ATTRIBUTES);
    let tree = parse(&at_the_limit, NO_LIMIT).unwrap();

    assert_eq!(tree.root().unwrap().attribute("a1023"), Some("1"));
    assert_eq!(
        parse(&tag(MAX_ATTRIBUTES + 1), NO_LIMIT).map(|_| ()),
        Err(XmlError::TooManyAttributes)
    );
}

#[test]
fn an_element_encloses_exactly_its_own_subtree() {
    let tree = parse("<r><a><b/><c><d/></c></a><e/></r>", NO_LIMIT).unwrap();
    let named = |name: &str| tree.nodes().find(|node| node.name() == name).unwrap();

    assert!(named("a").encloses(named("a")));
    assert!(named("a").encloses(named("d")));
    assert!(named("r").encloses(named("e")));
    assert!(!named("a").encloses(named("e")));
    assert!(!named("c").encloses(named("b")));
    assert!(!named("d").encloses(named("c")));
}

#[test]
fn elements_left_open_by_damage_enclose_everything_read_after_them() {
    let tree = parse("<r><a><b/><c>", NO_LIMIT).unwrap();
    let named = |name: &str| tree.nodes().find(|node| node.name() == name).unwrap();

    assert!(tree.damaged_at.is_some());
    assert!(named("r").encloses(named("c")));
    assert!(named("a").encloses(named("c")));
    assert!(!named("b").encloses(named("c")));
}

#[test]
fn a_cancelled_parse_stops_with_cancelled() {
    let text = format!("<root>{}</root>", "<a/>".repeat(10_000));

    let parsed = interruptible(Arc::new(|| true), || parse(&text, NO_LIMIT));

    assert_eq!(parsed.err(), Some(XmlError::Cancelled));
}

fn elements_of(elements: usize, attributes: usize) -> String {
    let list: String = (0..attributes)
        .map(|attribute| format!(" a{attribute}=\"\""))
        .collect();
    format!("<r>{}</r>", format!("<e{list}/>").repeat(elements))
}

#[test]
fn elements_and_attributes_are_each_refused_one_past_their_own_budget() {
    let text = elements_of(100, 100);
    let elements = 1 + 100;
    let attributes = 100 * 100;

    let exact = Budget {
        elements,
        attributes,
    };

    assert!(parse(&text, exact).is_ok());
    assert_eq!(
        parse(
            &text,
            Budget {
                elements: elements - 1,
                ..exact
            }
        )
        .map(|_| ()),
        Err(XmlError::TooManyElements)
    );
    assert_eq!(
        parse(
            &text,
            Budget {
                attributes: attributes - 1,
                ..exact
            }
        )
        .map(|_| ()),
        Err(XmlError::TooManyAttributesInAll)
    );
}

#[test]
fn elements_of_three_attributes_each_fill_the_element_budget_before_the_attribute_one() {
    let elements = 1 + 10_000;
    let text = elements_of(elements - 1, 3);

    assert!(parse(&text, Budget::for_elements(elements)).is_ok());
    assert_eq!(
        parse(&text, Budget::for_elements(elements - 1)).map(|_| ()),
        Err(XmlError::TooManyElements)
    );
}

#[test]
fn an_attribute_flood_within_the_element_budget_is_refused() {
    let elements = 1_000;
    let text = elements_of(elements - 1, MAX_ATTRIBUTES);

    assert_eq!(
        parse(&text, Budget::for_elements(elements)).map(|_| ()),
        Err(XmlError::TooManyAttributesInAll)
    );
}
