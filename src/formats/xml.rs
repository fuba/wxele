use crate::Result;
use quick_xml::{NsReader, events::Event, name::ResolveResult};
use std::{collections::BTreeMap, sync::Arc};
#[derive(Debug, Clone)]
pub enum Node {
    Element(Element),
    Text(String),
    Raw(String),
}

pub(super) fn same_markup(left: &[u8], right: &[u8]) -> bool {
    compare_markup(left, right, false, 0)
}

pub(super) fn same_markup_ignoring_redundant_bindings(left: &[u8], right: &[u8]) -> bool {
    compare_markup(left, right, true, 0)
}

pub(super) fn same_content_types_markup(left: &[u8], right: &[u8]) -> bool {
    // OPC Types has element-only content. Indentation between its declarations
    // is insignificant, while the declarations themselves remain fully checked.
    compare_markup(left, right, false, 1)
}

#[test]
fn content_type_comparison_ignores_only_manifest_indentation() {
    let compact = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#;
    let indented = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="xml" ContentType="application/xml"/>
</Types>"#;
    let altered = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="xml" ContentType="text/xml"/>
</Types>"#;
    let text = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
    <Default Extension="xml" ContentType="application/xml"> </Default>
</Types>"#;
    assert!(same_content_types_markup(compact, indented));
    assert!(!same_content_types_markup(compact, altered));
    assert!(!same_content_types_markup(compact, text));
    assert!(!same_markup(compact, indented));
}

#[test]
fn markup_comparison_ignores_only_inherited_namespace_duplicates() {
    let inherited = br#"<r xmlns="a" xmlns:p="b"><p:x><y/></p:x></r>"#;
    let repeated = br#"<r xmlns="a" xmlns:p="b"><p:x xmlns="a" xmlns:p="b"><y/></p:x></r>"#;
    let rebound = br#"<r xmlns="a" xmlns:p="b"><p:x xmlns="a" xmlns:p="c"><y/></p:x></r>"#;
    let extra = br#"<r xmlns="a" xmlns:p="b"><p:x unknown="1"><y/></p:x></r>"#;
    assert!(!same_markup(inherited, repeated));
    assert!(same_markup_ignoring_redundant_bindings(inherited, repeated));
    assert!(!same_markup_ignoring_redundant_bindings(inherited, rebound));
    assert!(!same_markup_ignoring_redundant_bindings(inherited, extra));
}

#[test]
fn markup_comparison_compares_decoded_character_references() {
    let literal = br#"<r><formula>SUM(" +1 ")</formula></r>"#;
    let escaped = br#"<r><formula>SUM(&quot; +1 &#34;)</formula></r>"#;
    let changed = br#"<r><formula>SUM(&quot;+1 &#34;)</formula></r>"#;
    let comment = br#"<r><formula>SUM(&quot; +1 <!--keep-->&quot;)</formula></r>"#;
    assert!(same_markup(literal, escaped));
    assert!(!same_markup(literal, changed));
    assert!(!same_markup(literal, comment));
}

#[test]
fn markup_comparison_accepts_utf8_alias_with_utf8_content() {
    let standard = "<?xml version='1.0' encoding='UTF-8'?><r>日本語</r>";
    let alias = "<?xml version='1.0' encoding='utf8'?><r>日本語</r>";
    let other = "<?xml version='1.0' encoding='windows-1252'?><r>日本語</r>";
    let changed = "<?xml version='1.0' encoding='utf8'?><r>中国語</r>";
    assert!(same_markup(standard.as_bytes(), alias.as_bytes()));
    assert!(!same_markup(standard.as_bytes(), other.as_bytes()));
    assert!(!same_markup(standard.as_bytes(), changed.as_bytes()));
}

fn compare_markup(
    left: &[u8],
    right: &[u8],
    ignore_redundant_bindings: bool,
    whitespace_depth: usize,
) -> bool {
    use quick_xml::{Reader, events::BytesStart};

    type Bindings = BTreeMap<String, String>;

    fn without_utf8_declaration(bytes: &[u8]) -> &[u8] {
        let mut reader = Reader::from_reader(bytes);
        if let Ok(Event::Decl(declaration)) = reader.read_event()
            && declaration
                .version()
                .is_ok_and(|version| version.as_ref() == "1.0")
            && declaration.encoding().is_none_or(|encoding| {
                encoding.is_ok_and(|encoding| {
                    encoding.eq_ignore_ascii_case("UTF-8")
                        || (encoding.eq_ignore_ascii_case("UTF8")
                            && std::str::from_utf8(bytes).is_ok())
                })
            })
            && declaration.standalone().is_none_or(|standalone| {
                standalone.is_ok_and(|value| matches!(value.as_ref(), "yes" | "no"))
            })
            && !bytes
                .windows(b"<!DOCTYPE".len())
                .any(|part| part == b"<!DOCTYPE")
        {
            &bytes[reader.buffer_position() as usize..]
        } else {
            bytes
        }
    }

    fn attributes<'a>(
        tag: &'a BytesStart<'_>,
        bindings: Option<&mut Vec<Bindings>>,
    ) -> Option<Vec<(&'a str, std::borrow::Cow<'a, str>)>> {
        let mut attrs = tag
            .attributes()
            .map(|attr| attr.map(|attr| (attr.key.0, attr.value)))
            .collect::<std::result::Result<Vec<_>, _>>()
            .ok()?;
        attrs.sort_unstable_by(|a, b| a.0.cmp(b.0));
        if let Some(bindings) = bindings {
            let mut visible = bindings.last().cloned().unwrap_or_default();
            attrs.retain(|(name, value)| {
                if *name == "xmlns" || name.starts_with("xmlns:") {
                    if visible
                        .get(*name)
                        .is_some_and(|inherited| inherited == value.as_ref())
                    {
                        return false;
                    }
                    visible.insert((*name).to_owned(), value.to_string());
                }
                true
            });
            bindings.push(visible);
        }
        Some(attrs)
    }

    fn next_event<'a>(
        reader: &mut Reader<&'a [u8]>,
        skip_indentation: bool,
    ) -> quick_xml::Result<Event<'a>> {
        loop {
            let event = reader.read_event()?;
            if !skip_indentation
                || !matches!(&event, Event::Text(text) if text.as_ref().bytes().all(|byte| {
                    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
                }))
            {
                return Ok(event);
            }
        }
    }

    fn read_text_run<'a>(
        reader: &mut Reader<&'a [u8]>,
        mut event: Event<'a>,
    ) -> Option<(String, Event<'a>)> {
        let mut text = String::new();
        loop {
            match event {
                Event::Text(chunk) => {
                    text.push_str(&chunk.xml_content(quick_xml::XmlVersion::Explicit1_0));
                }
                Event::GeneralRef(reference) => {
                    let reference = format!("&{};", reference.as_ref());
                    text.push_str(&quick_xml::escape::unescape(&reference).ok()?);
                }
                _ => return Some((text, event)),
            }
            event = reader.read_event().ok()?;
        }
    }

    let mut left = Reader::from_reader(without_utf8_declaration(left));
    let mut right = Reader::from_reader(without_utf8_declaration(right));
    left.config_mut().expand_empty_elements = true;
    right.config_mut().expand_empty_elements = true;
    let mut depth = 0_usize;
    let mut left_bindings = Vec::new();
    let mut right_bindings = Vec::new();
    let mut pending = None;
    loop {
        let skip_indentation = depth <= whitespace_depth;
        let pair = pending.take().unwrap_or_else(|| {
            (
                next_event(&mut left, skip_indentation),
                next_event(&mut right, skip_indentation),
            )
        });
        match pair {
            (Ok(Event::Eof), Ok(Event::Eof)) => return true,
            (Ok(Event::Start(a)), Ok(Event::Start(b)))
            | (Ok(Event::Empty(a)), Ok(Event::Empty(b))) => {
                if a.name() != b.name()
                    || !matches!(
                        (
                            attributes(&a, ignore_redundant_bindings.then_some(&mut left_bindings)),
                            attributes(&b, ignore_redundant_bindings.then_some(&mut right_bindings)),
                        ),
                        (Some(left), Some(right)) if left == right
                    )
                {
                    return false;
                }
                depth += 1;
            }
            (Ok(Event::End(a)), Ok(Event::End(b))) if a == b => {
                depth = depth.saturating_sub(1);
                if ignore_redundant_bindings {
                    left_bindings.pop();
                    right_bindings.pop();
                }
            }
            (
                Ok(a @ (Event::Text(_) | Event::GeneralRef(_))),
                Ok(b @ (Event::Text(_) | Event::GeneralRef(_))),
            ) => {
                let (Some((left_text, a)), Some((right_text, b))) =
                    (read_text_run(&mut left, a), read_text_run(&mut right, b))
                else {
                    return false;
                };
                if left_text != right_text {
                    return false;
                }
                pending = Some((Ok(a), Ok(b)));
            }
            (Ok(a), Ok(b)) if a == b => {}
            _ => return false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    namespace: Option<Arc<str>>,
    attribute_aliases: Vec<(String, String)>,
    bindings: Arc<BTreeMap<String, String>>,
    resolved: bool,
}
impl Element {
    pub(super) fn clone_with_children(&self, children: Vec<Node>) -> Self {
        Self {
            name: self.name.clone(),
            attrs: self.attrs.clone(),
            children,
            namespace: self.namespace.clone(),
            attribute_aliases: self.attribute_aliases.clone(),
            bindings: self.bindings.clone(),
            resolved: self.resolved,
        }
    }

    pub fn new(n: &str) -> Self {
        Self {
            name: n.into(),
            attrs: vec![],
            children: vec![],
            namespace: None,
            attribute_aliases: vec![],
            bindings: Arc::new(BTreeMap::new()),
            resolved: false,
        }
    }
    /// Construct a child in the parent's vocabulary even when the document uses
    /// a prefix and explicitly resets the default namespace.
    pub fn new_child(&self, local: &str) -> Self {
        let mut child = Self::new(
            &self
                .name
                .rsplit_once(':')
                .map(|(prefix, _)| format!("{prefix}:{local}"))
                .unwrap_or_else(|| local.to_string()),
        );
        child.namespace = self.namespace.clone();
        child.bindings = self.bindings.clone();
        child.resolved = self.resolved;
        child
    }
    pub(super) fn clone_in_vocabulary(&self, parent: &Self) -> Self {
        let mut element = self.clone();
        if let Some(uri) = parent.namespace_uri()
            && self.namespace_uri() != Some(uri)
        {
            let preferred = parent.name.split_once(':').map_or("", |(prefix, _)| prefix);
            let prefix = element.ensure_namespace(preferred, uri);
            element.name = if prefix.is_empty() {
                self.local().to_owned()
            } else {
                format!("{prefix}:{}", self.local())
            };
            element.namespace = parent.namespace.clone();
        }
        element
    }
    pub fn value_child(&self, local: &str, value: &str) -> Self {
        let mut child = self.new_child(local);
        child.children.push(Node::Text(value.to_string()));
        child
    }
    pub fn with(mut self, k: &str, v: &str) -> Self {
        self.set(k, v);
        self
    }
    /// Make a vocabulary available without rebinding a source prefix (or the
    /// source default namespace) that already means something else.
    pub(crate) fn ensure_namespace(&mut self, preferred: &str, uri: &str) -> String {
        if !self.resolved
            || self
                .bindings
                .get(preferred)
                .map(String::as_str)
                .unwrap_or("")
                == uri
        {
            self.set(
                &if preferred.is_empty() {
                    "xmlns".into()
                } else {
                    format!("xmlns:{preferred}")
                },
                uri,
            );
            return preferred.into();
        }
        if let Some((prefix, _)) = self
            .bindings
            .iter()
            .find(|(prefix, bound)| !prefix.is_empty() && bound.as_str() == uri)
        {
            return prefix.clone();
        }
        let stem = if preferred.is_empty() {
            canonical_prefix(uri).unwrap_or("ns")
        } else {
            preferred
        };
        let prefix = if !self.bindings.contains_key(stem) {
            stem.into()
        } else {
            (1..)
                .map(|i| format!("{stem}{i}"))
                .find(|p| !self.bindings.contains_key(p))
                .unwrap()
        };
        self.set(&format!("xmlns:{prefix}"), uri);
        prefix
    }
    pub fn set(&mut self, k: &str, v: &str) {
        let key = self
            .attribute_aliases
            .iter()
            .find(|(canonical, original)| {
                canonical == k && self.attrs.iter().any(|(key, _)| key == original)
            })
            .map(|(_, original)| original.clone())
            .unwrap_or_else(|| self.qualified_attribute(k));
        if let Some(a) = self.attrs.iter_mut().find(|a| a.0 == key) {
            a.1 = v.into()
        } else {
            self.attrs.push((key, v.into()))
        }
        if k == "xmlns" || k.starts_with("xmlns:") {
            let prefix = k.strip_prefix("xmlns:").unwrap_or("");
            Arc::make_mut(&mut self.bindings).insert(prefix.into(), v.into());
            if self.name.split_once(':').map(|(p, _)| p).unwrap_or("") == prefix {
                self.namespace = (!v.is_empty()).then(|| Arc::from(v));
                self.resolved = true;
            }
        }
    }
    fn qualified_attribute(&mut self, key: &str) -> String {
        let Some((preferred, local)) = key.split_once(':') else {
            return key.into();
        };
        let Some(namespace) = canonical_namespace(preferred) else {
            return key.into();
        };
        if preferred == "xml" || self.bindings.get(preferred).is_some_and(|s| s == namespace) {
            return key.into();
        }
        let prefix = self
            .bindings
            .iter()
            .find(|(prefix, uri)| !prefix.is_empty() && uri.as_str() == namespace)
            .map(|(prefix, _)| prefix.clone())
            .unwrap_or_else(|| {
                let prefix = if !self.bindings.contains_key(preferred) {
                    preferred.into()
                } else {
                    (1..)
                        .map(|i| format!("{preferred}{i}"))
                        .find(|p| !self.bindings.contains_key(p))
                        .unwrap()
                };
                self.attrs
                    .push((format!("xmlns:{prefix}"), namespace.into()));
                Arc::make_mut(&mut self.bindings).insert(prefix.clone(), namespace.into());
                prefix
            });
        let actual = format!("{prefix}:{local}");
        if actual != key {
            self.attribute_aliases.push((key.into(), actual.clone()));
        }
        actual
    }
    pub fn attr(&self, k: &str) -> Option<&str> {
        if let Some((_, original)) = self
            .attribute_aliases
            .iter()
            .find(|(canonical, _)| canonical == k)
            && let Some((_, value)) = self.attrs.iter().find(|(key, _)| key == original)
        {
            return Some(value);
        }
        if self.canonical_binding_conflicts(k) {
            return None;
        }
        self.attrs.iter().find(|a| a.0 == k).map(|a| a.1.as_str())
    }
    pub(super) fn matches_attribute_name(&self, name: &str, canonical: &str) -> bool {
        match (name.split_once(':'), canonical.split_once(':')) {
            (Some((prefix, local)), Some((expected_prefix, expected_local))) => {
                local == expected_local
                    && canonical_namespace(expected_prefix).is_some_and(|namespace| {
                        self.bindings
                            .get(prefix)
                            .is_some_and(|bound| bound == namespace)
                    })
            }
            (None, None) => name == canonical,
            _ => false,
        }
    }
    pub(super) fn attribute_values_mut(
        &mut self,
        namespace: &str,
    ) -> impl Iterator<Item = &mut String> {
        let bindings = &self.bindings;
        self.attrs.iter_mut().filter_map(move |(name, value)| {
            let (prefix, _) = name.split_once(':')?;
            bindings
                .get(prefix)
                .is_some_and(|uri| uri == namespace)
                .then_some(value)
        })
    }
    fn canonical_binding_conflicts(&self, key: &str) -> bool {
        key.split_once(':')
            .and_then(|(prefix, _)| canonical_namespace(prefix).map(|uri| (prefix, uri)))
            .is_some_and(|(prefix, uri)| {
                self.bindings.get(prefix).is_some_and(|bound| bound != uri)
            })
    }
    pub(super) fn remove_revision_uids(&mut self) {
        self.attrs.retain(|(key, _)| {
            !key.strip_suffix(":uid").and_then(|prefix| self.bindings.get(prefix))
                .is_some_and(|uri| matches!(uri.as_str(),
                    "http://schemas.microsoft.com/office/spreadsheetml/2014/revision"
                    | "http://schemas.microsoft.com/office/spreadsheetml/2016/revision3"))
        });
        for child in self.elements_mut() {
            child.remove_revision_uids();
        }
    }
    pub fn remove_attribute(&mut self, key: &str) {
        let original = self
            .attribute_aliases
            .iter()
            .find(|(canonical, _)| canonical == key)
            .map(|(_, original)| original.clone());
        if let Some(original) = original {
            self.attrs.retain(|(name, _)| name != &original);
        } else if !self.canonical_binding_conflicts(key) {
            self.attrs.retain(|(name, _)| name != key);
        }
        self.attribute_aliases
            .retain(|(canonical, _)| canonical != key);
    }
    /// Resolved element namespace for parsed XML and children constructed from it.
    pub fn namespace_uri(&self) -> Option<&str> {
        self.namespace.as_deref()
    }
    pub(super) fn normalize_vocabulary_prefixes(&mut self, namespace: &str) {
        if self.namespace_uri() != Some(namespace) {
            return;
        }
        self.name = self.local().to_owned();
        self.attrs
            .retain(|(name, value)| !(name.starts_with("xmlns:") && value == namespace));
        Arc::make_mut(&mut self.bindings)
            .retain(|prefix, uri| prefix.is_empty() || uri != namespace);
        for child in self.elements_mut() {
            child.normalize_vocabulary_prefixes(namespace);
        }
    }
    pub(super) fn inherits_parent_vocabulary(&self) -> bool {
        !self.resolved && !self.name.contains(':')
    }
    /// Resolve a newly constructed, self-contained XML subtree before grafting
    /// it into a source document whose preferred prefixes may be occupied.
    pub(crate) fn resolve_created_namespaces(&mut self) {
        fn visit(e: &mut Element, parent: &Arc<BTreeMap<String, String>>) {
            let mut bindings = parent.clone();
            for (name, value) in &e.attrs {
                if name == "xmlns" || name.starts_with("xmlns:") {
                    Arc::make_mut(&mut bindings).insert(
                        name.strip_prefix("xmlns:").unwrap_or("").into(),
                        value.clone(),
                    );
                }
            }
            let prefix = e
                .name
                .split_once(':')
                .map(|(prefix, _)| prefix)
                .unwrap_or("");
            e.namespace = bindings
                .get(prefix)
                .filter(|uri| !uri.is_empty())
                .map(|uri| Arc::from(uri.as_str()));
            e.bindings = bindings.clone();
            e.resolved = true;
            e.attribute_aliases.clear();
            for (name, _) in &e.attrs {
                if let Some((prefix, local)) = name.split_once(':')
                    && let Some(uri) = bindings.get(prefix)
                    && let Some(canonical) = canonical_prefix(uri)
                {
                    let key = format!("{canonical}:{local}");
                    if key != *name {
                        e.attribute_aliases.push((key, name.clone()));
                    }
                }
            }
            for child in e.elements_mut() {
                visit(child, &bindings);
            }
        }
        visit(self, &base_bindings());
    }
    pub(crate) fn child_ns(&self, name: &str, namespace: &str) -> Option<&Element> {
        self.elements()
            .find(|e| e.local() == name && e.namespace_uri() == Some(namespace))
    }
    pub(crate) fn child_ns_mut(&mut self, name: &str, namespace: &str) -> Option<&mut Element> {
        self.elements_mut()
            .find(|e| e.local() == name && e.namespace_uri() == Some(namespace))
    }
    pub(super) fn child_in_vocabulary(&self, name: &str) -> Option<&Element> {
        self.child_ns(name, self.namespace_uri()?)
    }
    pub(super) fn child_in_vocabulary_mut(&mut self, name: &str) -> Option<&mut Element> {
        let namespace = self.namespace.clone()?;
        self.child_ns_mut(name, &namespace)
    }
    pub(crate) fn remove_ns(&mut self, name: &str, namespace: &str) {
        self.children.retain(|n|!matches!(n,Node::Element(e) if e.local()==name&&e.namespace_uri()==Some(namespace)));
    }
    pub fn local(&self) -> &str {
        self.name.rsplit(':').next().unwrap_or(&self.name)
    }
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| {
            if let Node::Element(e) = n {
                Some(e)
            } else {
                None
            }
        })
    }
    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(|n| {
            if let Node::Element(e) = n {
                Some(e)
            } else {
                None
            }
        })
    }
    pub fn child(&self, n: &str) -> Option<&Element> {
        self.elements().find(|e| e.local() == n)
    }
    pub fn child_mut(&mut self, n: &str) -> Option<&mut Element> {
        self.elements_mut().find(|e| e.local() == n)
    }
    pub fn all<'a>(&'a self, n: &str, out: &mut Vec<&'a Element>) {
        if self.local() == n {
            out.push(self)
        }
        for e in self.elements() {
            e.all(n, out)
        }
    }
    pub fn text(&self) -> String {
        let mut s = String::new();
        for n in &self.children {
            match n {
                Node::Text(t) => s.push_str(t),
                Node::Element(e) => s.push_str(&e.text()),
                _ => {}
            }
        }
        s
    }
    pub fn value(n: &str, v: &str) -> Self {
        let mut e = Self::new(n);
        e.children.push(Node::Text(v.into()));
        e
    }
    pub fn push(&mut self, e: Element) {
        self.children.push(Node::Element(e));
    }
    pub fn remove(&mut self, n: &str) {
        self.children
            .retain(|c| !matches!(c,Node::Element(e)if e.local()==n))
    }
    fn serialize(
        &self,
        s: &mut String,
        parent: &Arc<BTreeMap<String, String>>,
        parent_vocabulary: Option<&str>,
    ) {
        fn bind(
            scope: &mut Arc<BTreeMap<String, String>>,
            extra: &mut BTreeMap<String, String>,
            prefix: &str,
            uri: &str,
        ) {
            if scope.get(prefix).map(String::as_str).unwrap_or("") != uri {
                Arc::make_mut(scope).insert(prefix.into(), uri.into());
                extra.insert(
                    if prefix.is_empty() {
                        "xmlns".into()
                    } else {
                        format!("xmlns:{prefix}")
                    },
                    uri.into(),
                );
            }
        }
        let mut scope = parent.clone();
        for (key, value) in &self.attrs {
            if key == "xmlns" || key.starts_with("xmlns:") {
                let prefix = key.strip_prefix("xmlns:").unwrap_or("");
                if scope.get(prefix) != Some(value) {
                    Arc::make_mut(&mut scope).insert(prefix.into(), value.clone());
                }
            }
        }
        let mut extra = BTreeMap::new();
        let prefix = self
            .name
            .split_once(':')
            .map(|(prefix, _)| prefix)
            .unwrap_or("");
        let vocabulary = if self.resolved {
            self.namespace_uri()
        } else if prefix.is_empty() {
            parent_vocabulary
                .or_else(|| scope.get("").filter(|s| !s.is_empty()).map(String::as_str))
        } else {
            canonical_namespace(prefix).or_else(|| scope.get(prefix).map(String::as_str))
        }
        .map(str::to_owned);
        if self.resolved {
            // Retain the complete source context when a subtree is grafted.
            // This also protects prefix references in QName-valued extension
            // attributes whose vocabulary is not otherwise understood.
            for (prefix, uri) in self.bindings.iter() {
                bind(&mut scope, &mut extra, prefix, uri);
            }
            let prefix = self
                .name
                .split_once(':')
                .map(|(prefix, _)| prefix)
                .unwrap_or("");
            if let Some(uri) = self.namespace_uri() {
                bind(&mut scope, &mut extra, prefix, uri);
            } else if prefix.is_empty() {
                bind(&mut scope, &mut extra, "", "");
            }
        } else if let Some(uri) = &vocabulary {
            bind(&mut scope, &mut extra, prefix, uri);
        }
        s.push('<');
        s.push_str(&self.name);
        for (k, v) in &self.attrs {
            s.push(' ');
            s.push_str(k);
            s.push_str("=\"");
            s.push_str(&escape(extra.get(k).unwrap_or(v)));
            s.push('"')
        }
        for (key, value) in &extra {
            if !self.attrs.iter().any(|(existing, _)| existing == key) {
                s.push(' ');
                s.push_str(key);
                s.push_str("=\"");
                s.push_str(&escape(value));
                s.push('"');
            }
        }
        if self.children.is_empty() {
            s.push_str("/>");
            return;
        }
        s.push('>');
        for n in &self.children {
            match n {
                Node::Element(e) => e.serialize(s, &scope, vocabulary.as_deref()),
                Node::Text(t) => s.push_str(&escape(t)),
                Node::Raw(r) => s.push_str(r),
            }
        }
        s.push_str("</");
        s.push_str(&self.name);
        s.push('>')
    }
    pub fn bytes(&self) -> Vec<u8> {
        let mut s = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>".to_string();
        self.serialize(&mut s, &base_bindings(), None);
        s.into_bytes()
    }
}
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
fn base_bindings() -> Arc<BTreeMap<String, String>> {
    Arc::new(BTreeMap::from([
        ("".into(), "".into()),
        ("xml".into(), "http://www.w3.org/XML/1998/namespace".into()),
    ]))
}
pub fn parse(bytes: &[u8]) -> Result<Element> {
    let mut r = NsReader::from_reader(bytes);
    let mut namespace_pool = BTreeMap::<String, Arc<str>>::new();
    r.config_mut().trim_text(false);
    let mut stack: Vec<Element> = vec![];
    let mut root = None;
    let mut nodes = 0usize;
    loop {
        let event = r.read_event().map_err(|e| e.to_string())?;
        let empty = matches!(&event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let mut n = Element::new(e.name().as_ref());
                n.resolved = true;
                if let ResolveResult::Bound(namespace) = r.resolver().resolve_element(e.name()).0 {
                    n.namespace = Some(
                        namespace_pool
                            .entry(namespace.0.to_string())
                            .or_insert_with(|| Arc::from(namespace.0))
                            .clone(),
                    );
                }
                for a in e.attributes() {
                    let a = a.map_err(|e| e.to_string())?;
                    if let (ResolveResult::Bound(namespace), local) =
                        r.resolver().resolve_attribute(a.key)
                        && let Some(prefix) = canonical_prefix(namespace.0)
                    {
                        let canonical = format!("{prefix}:{}", local.as_ref());
                        if canonical != a.key.as_ref() {
                            n.attribute_aliases
                                .push((canonical, a.key.as_ref().to_string()));
                        }
                    }
                    n.attrs.push((
                        a.key.as_ref().to_string(),
                        a.normalized_value(quick_xml::XmlVersion::Explicit1_0)
                            .map_err(|e| e.to_string())?
                            .into_owned(),
                    ));
                }
                let mut bindings = stack
                    .last()
                    .map(|p| p.bindings.clone())
                    .unwrap_or_else(base_bindings);
                for (key, value) in &n.attrs {
                    if key == "xmlns" || key.starts_with("xmlns:") {
                        Arc::make_mut(&mut bindings).insert(
                            key.strip_prefix("xmlns:").unwrap_or("").into(),
                            value.clone(),
                        );
                    }
                }
                n.bindings = bindings;
                nodes += 1;
                if nodes > 2_000_000 || stack.len() > 256 {
                    return Err("XML の複雑度が上限を超えています".into());
                }
                if empty {
                    if let Some(p) = stack.last_mut() {
                        p.push(n)
                    } else {
                        root = Some(n)
                    }
                } else {
                    stack.push(n)
                }
            }
            Event::End(_) => {
                let n = stack.pop().ok_or("XML の閉じタグが不正です")?;
                if let Some(p) = stack.last_mut() {
                    p.push(n)
                } else {
                    root = Some(n)
                }
            }
            Event::Text(t) => {
                if let Some(p) = stack.last_mut() {
                    let decoded = t.xml_content(quick_xml::XmlVersion::Explicit1_0);
                    p.children.push(Node::Text(
                        quick_xml::escape::unescape(&decoded)
                            .map_err(|e| e.to_string())?
                            .into_owned(),
                    ))
                }
            }
            Event::GeneralRef(t) => {
                if let Some(p) = stack.last_mut() {
                    let s = format!("&{};", t.as_ref());
                    p.children.push(Node::Text(
                        quick_xml::escape::unescape(&s)
                            .map_err(|e| e.to_string())?
                            .into_owned(),
                    ))
                }
            }
            Event::CData(t) => {
                if let Some(p) = stack.last_mut() {
                    p.children.push(Node::Text(t.into_inner().into_owned()))
                }
            }
            Event::Comment(t) => {
                if let Some(p) = stack.last_mut() {
                    p.children.push(Node::Raw(format!("<!--{}-->", t.as_ref())))
                }
            }
            Event::DocType(_) => return Err("DTD を含む XML は読み込めません".into()),
            Event::Eof => break,
            _ => {}
        }
    }
    root.ok_or("XML ルートがありません".into())
}

fn canonical_prefix(namespace: &str) -> Option<&'static str> {
    Some(match namespace {
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships" => "r",
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main" => "w",
        "http://schemas.openxmlformats.org/drawingml/2006/main" => "a",
        "http://schemas.openxmlformats.org/presentationml/2006/main" => "p",
        "http://schemas.openxmlformats.org/drawingml/2006/chart" => "c",
        "http://schemas.microsoft.com/office/drawing/2017/03/chart" => "c16r3",
        "http://schemas.openxmlformats.org/markup-compatibility/2006" => "mc",
        "urn:schemas-microsoft-com:vml" => "v",
        "urn:schemas-microsoft-com:office:office" => "o",
        "http://www.w3.org/XML/1998/namespace" => "xml",
        "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" => "xdr",
        "http://schemas.openxmlformats.org/drawingml/2006/picture" => "pic",
        _ => return None,
    })
}
fn canonical_namespace(prefix: &str) -> Option<&'static str> {
    Some(match prefix {
        "r" => "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        "w" => "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
        "a" => "http://schemas.openxmlformats.org/drawingml/2006/main",
        "p" => "http://schemas.openxmlformats.org/presentationml/2006/main",
        "c" => "http://schemas.openxmlformats.org/drawingml/2006/chart",
        "c16r3" => "http://schemas.microsoft.com/office/drawing/2017/03/chart",
        "mc" => "http://schemas.openxmlformats.org/markup-compatibility/2006",
        "v" => "urn:schemas-microsoft-com:vml",
        "o" => "urn:schemas-microsoft-com:office:office",
        "xml" => "http://www.w3.org/XML/1998/namespace",
        "xdr" => "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing",
        "pic" => "http://schemas.openxmlformats.org/drawingml/2006/picture",
        _ => return None,
    })
}

#[cfg(test)]
mod namespace_tests {
    use super::*;
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    #[test]
    fn utf8_bom_preserves_empty_elements_and_following_siblings() {
        let root = parse(b"\xef\xbb\xbf<?xml version='1.0' encoding='UTF-8'?><root><empty/><next>value</next></root>")
            .unwrap();
        assert!(root.child("empty").unwrap().elements().next().is_none());
        assert_eq!(root.child("next").unwrap().text(), "value");
    }
    #[test]
    fn ensuring_a_vocabulary_preserves_source_defaults_and_fresh_children_use_the_parent_vocabulary()
     {
        let mut root=parse(format!(r#"<a:root xmlns:a="{W}" xmlns="urn:foreign-default" xmlns:w="urn:foreign-word"><extra kind="w:Thing"/></a:root>"#).as_bytes()).unwrap();
        assert_eq!(root.ensure_namespace("", W), "a");
        assert_eq!(root.ensure_namespace("w", W), "a");
        root.push(Element::new("p"));
        let result = parse(&root.bytes()).unwrap();
        assert_eq!(result.attr("xmlns"), Some("urn:foreign-default"));
        assert_eq!(
            result.child("extra").unwrap().namespace_uri(),
            Some("urn:foreign-default")
        );
        assert_eq!(result.child("p").unwrap().namespace_uri(), Some(W));
    }
    #[test]
    fn canonical_access_updates_the_owned_attribute_and_keeps_foreign_collisions() {
        let mut root=parse(format!(r#"<a:p xmlns:a="{W}" xmlns:q="{R}" xmlns:w="urn:foreign-word" xmlns:r="urn:foreign-rel" a:val="owned" w:val="foreign" q:id="owned-id" r:id="foreign-id"/>"#).as_bytes()).unwrap();
        assert_eq!(root.attr("w:val"), Some("owned"));
        root.remove_attribute("w:val");
        assert_eq!(root.attr("w:val"), None);
        assert!(
            root.attrs
                .iter()
                .any(|(k, v)| k == "w:val" && v == "foreign")
        );
        root.set("w:val", "changed");
        root.set("r:id", "changed-id");
        let result = parse(&root.bytes()).unwrap();
        assert_eq!(result.attr("w:val"), Some("changed"));
        assert_eq!(result.attr("r:id"), Some("changed-id"));
        assert!(
            result
                .attrs
                .iter()
                .any(|(k, v)| k == "r:id" && v == "foreign-id")
        );
        assert_eq!(result.attr("xmlns:w"), Some("urn:foreign-word"));
    }
    #[test]
    fn generated_attributes_allocate_prefixes_without_using_the_default_namespace() {
        let root=parse(format!(r#"<p xmlns="{W}" xmlns:w="urn:foreign-word" xmlns:w1="urn:occupied" xmlns:r="urn:foreign-rel" xmlns:r1="urn:occupied-rel"/>"#).as_bytes()).unwrap();
        let mut child = root.new_child("headerReference");
        child.set("w:type", "first");
        child.set("r:id", "new-id");
        let result = parse(&child.bytes()).unwrap();
        assert_eq!(result.namespace_uri(), Some(W));
        assert_eq!(result.attr("w:type"), Some("first"));
        assert_eq!(result.attr("r:id"), Some("new-id"));
        assert!(result.attrs.iter().any(|(k, _)| k == "w2:type"));
        assert!(result.attrs.iter().any(|(k, _)| k == "r2:id"));
        assert_eq!(result.attr("xmlns:w"), Some("urn:foreign-word"));
    }
    #[test]
    fn grafted_subtrees_retain_prefix_valued_extensions_and_default_namespace_resets() {
        let source=parse(format!(r#"<a:root xmlns:a="{W}" xmlns:w="urn:foreign-word" xmlns:r="urn:foreign-rel" xmlns:q="{R}" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><a:p mc:Ignorable="w r" kind="q:Thing"><w:extra r:keep="yes"/><plain/></a:p></a:root>"#).as_bytes()).unwrap();
        let copied = source.child_ns("p", W).unwrap().clone();
        let mut dest=parse(format!(r#"<root xmlns="{W}" xmlns:a="urn:occupied-a" xmlns:w="{W}" xmlns:r="{R}" xmlns:q="urn:occupied-q"/>"#).as_bytes()).unwrap();
        dest.push(copied);
        let result = parse(&dest.bytes()).unwrap();
        let p = result.child_ns("p", W).unwrap();
        assert_eq!(p.attr("mc:Ignorable"), Some("w r"));
        assert_eq!(p.attr("kind"), Some("q:Thing"));
        assert_eq!(p.attr("xmlns:q"), Some(R));
        assert_eq!(
            p.child("extra").unwrap().namespace_uri(),
            Some("urn:foreign-word")
        );
        assert_eq!(p.child("plain").unwrap().namespace_uri(), None);
        assert_eq!(p.attr("xmlns:r"), Some("urn:foreign-rel"));
    }
}
