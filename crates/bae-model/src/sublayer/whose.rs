//! Whose each part of a sublayer is: which write it is from, and what undo
//! makes of that (`docs/spec/data-model.md`, section 5).
//!
//! Loro numbers every write ([`Write`]) and keeps, for each entry of a map and
//! each node of the tree, the one it is from. An undo step knows the write each
//! of its parts was from before and the one it made ([`Mark`]): it takes a
//! part back only while that is still from the write it made.
//!
//! What undo writes back is not new: it is as good as the write it was from
//! ([`Whose::same`]), here and, by the commit's message, on everybody's
//! computer.

use std::collections::BTreeMap;

use loro::{
    Container, ContainerTrait, IdLp, Lamport, LoroMap, LoroValue, TreeID, ValueOrContainer,
};
use rustc_hash::{FxHashMap, FxHashSet};

use super::{
    Act, K_ATTRS, K_EXPR, K_KEYS, K_NAME, K_REFS, K_SPEC, K_TYPE, K_VALUE, META, Revert, Sublayer,
    time_key,
};
use crate::attr::{AttrSpec, Expression, Keyframe};
use crate::error::Result;
use crate::event::Change;
use crate::ids::{AuthorId, SublayerId};
use crate::op::Op;
use crate::path::PrimPath;
use crate::prim::Specifier;
use crate::time::Time;
use crate::value::Value;

/// One write: by which client, and its number in the order all see.
pub(crate) type Write = IdLp;

/// How many parts brought back a commit tells the others of (about 45 bytes
/// each). Beyond, they are theirs who undid.
const TOLD: usize = 512;
const K_BACK: &str = "back";
const K_REVIVED: &str = "revived";

/// What of a prim (or of the sublayer's metadata) is somebody's, each on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Part {
    /// That it is, in what and where among its siblings.
    Place,
    Name,
    Type,
    Specifier,
    References,
    Value,
    Expression,
    Key(Time),
    /// An entry of the metadata, by its key.
    Meta,
}

/// A part a step wrote.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mark {
    pub part: Part,
    /// The write it was from before (`None`: it never was).
    pub was: Option<Write>,
    /// The one the step made.
    pub is: Option<Write>,
}

/// No prim: what is in the metadata.
pub(super) const NOWHERE: TreeID = TreeID {
    peer: u64::MAX,
    counter: i32::MAX,
};

/// What a part of an attribute was.
#[derive(Clone, Debug)]
pub(crate) enum Old {
    Value(Option<Value>),
    Expression(Option<Expression>),
    Key(Time, Option<Keyframe>),
}

impl Old {
    /// What `op` makes of `part`.
    pub fn of(op: &Op, part: Part) -> Option<Old> {
        Some(match (op, part) {
            (Op::SetValue { value, .. }, Part::Value) => Old::Value(value.clone()),
            (Op::SetExpression { expression, .. }, Part::Expression) => {
                Old::Expression(expression.clone())
            }
            (Op::SetKeyframe { keyframe, .. }, Part::Key(at)) => {
                Old::Key(at, Some(keyframe.clone()))
            }
            (Op::RemoveKeyframe { .. }, Part::Key(at)) => Old::Key(at, None),
            (Op::SetAttr { spec, .. }, part) => {
                let spec = spec.as_ref();
                match part {
                    Part::Value => Old::Value(spec.and_then(|s| s.value.clone())),
                    Part::Expression => Old::Expression(spec.and_then(|s| s.expression.clone())),
                    Part::Key(at) => Old::Key(at, spec.and_then(|s| s.keyframes.get(&at).cloned())),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    pub fn put(self, spec: &mut AttrSpec) {
        match self {
            Old::Value(value) => spec.value = value,
            Old::Expression(expression) => spec.expression = expression,
            Old::Key(at, Some(key)) => _ = spec.keyframes.insert(at, key),
            Old::Key(at, None) => _ = spec.keyframes.remove(&at),
        }
    }
}

/// One part of one attribute as of one write.
type Spot = (TreeID, String, Part, Option<Write>);

/// What a sublayer knows about whose what is, beyond the document.
#[derive(Default)]
pub(crate) struct Whose {
    /// Writes of undo and redo (and others that change nothing of whose a part
    /// is), and the ones they are as good as.
    same: FxHashMap<Write, Option<Write>>,
    /// Those not yet told the others.
    fresh: BTreeMap<Lamport, Option<Write>>,
    /// The moves among them that brought a deleted prim back.
    revived: Vec<Lamport>,
    /// Where a write was taken back (or done again) while another covers it:
    /// what there is instead of it when that is taken away.
    instead: FxHashMap<Spot, (Old, Option<Write>)>,
    /// What such a write was, once seen: for doing it again.
    held: FxHashMap<Spot, Old>,
    /// Nodes of an empty `over` that is gone, and the ones about the same prim now.
    stands: FxHashMap<TreeID, TreeID>,
}

impl Whose {
    /// `write` is as good as `old`, here only: nobody else has a step on that.
    pub fn is_as(&mut self, write: Option<Write>, old: Option<Write>) {
        if let Some(write) = write.filter(|w| Some(*w) != old) {
            self.same.insert(write, old);
        }
    }

    /// `write` is as good as `old`.
    pub fn bring(&mut self, write: Option<Write>, old: Option<Write>) {
        self.is_as(write, old);
        if let Some(write) = write.filter(|w| Some(*w) != old) {
            self.fresh.insert(write.lamport, old);
        }
    }

    /// `message` of a commit, with what it brings back.
    pub fn told(&mut self, message: &str) -> Option<String> {
        let mut fresh = std::mem::take(&mut self.fresh);
        let revived = std::mem::take(&mut self.revived);
        if fresh.len() > TOLD {
            fresh.clear();
        }
        if fresh.is_empty() && revived.is_empty() {
            return None;
        }
        let mut message: serde_json::Map<_, _> = serde_json::from_str(message).ok()?;
        let back = fresh.into_iter().map(|(at, old)| {
            let old = old.unwrap_or(IdLp::new(0, 0));
            serde_json::json!([at, old.peer, old.lamport])
        });
        message.insert(K_BACK.into(), back.collect());
        if !revived.is_empty() {
            message.insert(K_REVIVED.into(), revived.into());
        }
        Some(serde_json::Value::Object(message).to_string())
    }

    /// `write` brought back a deleted prim, put there by `old`.
    pub fn revive(&mut self, write: Option<Write>, old: Option<Write>) {
        self.bring(write, old);
        self.revived.extend(write.map(|w| w.lamport));
    }

    /// Nothing was taken back while covered: undoing the last step needs no look
    /// at what is under it.
    pub fn is_plain(&self) -> bool {
        self.instead.is_empty()
    }

    pub fn forget(&mut self) {
        self.instead.clear();
        self.held.clear();
        self.stands.clear();
    }

    /// `other` is about what the deleted `id` was about.
    pub fn stand_for(&mut self, id: TreeID, other: TreeID) {
        self.stands.insert(id, other);
    }

    pub fn stands_for(&self, id: TreeID) -> Option<TreeID> {
        self.stands.get(&id).copied()
    }

    /// Whether `other` stands for a deleted node.
    pub fn stands(&self, other: TreeID) -> bool {
        self.stands.values().any(|id| *id == other)
    }
}

/// A commit, as far as it tells whose what is.
struct Commit {
    peer: u64,
    lamports: std::ops::Range<Lamport>,
    by: Option<AuthorId>,
    back: FxHashMap<Lamport, Option<Write>>,
}

/// Reads whose writes are; mostly many of one commit after another.
pub(crate) struct Reader<'l> {
    layer: &'l Sublayer,
    last: Option<Commit>,
}

impl<'l> Reader<'l> {
    pub fn new(layer: &'l Sublayer) -> Self {
        Reader { layer, last: None }
    }

    /// The commit of `write`; `None` of the one that is being made.
    fn commit(&mut self, write: Write) -> Option<&Commit> {
        let has = |c: &Commit| c.peer == write.peer && c.lamports.contains(&write.lamport);
        if !self.last.as_ref().is_some_and(has) {
            let change = self.layer.doc.inner().get_change_of(write)?;
            let message = change.message.as_deref().unwrap_or_default();
            let message: serde_json::Value = serde_json::from_str(message).unwrap_or_default();
            let back = message[K_BACK].as_array().into_iter().flatten();
            let back = back.filter_map(|one| {
                let number = |i: usize| one[i].as_u64();
                let lamport = |i: usize| u32::try_from(number(i)?).ok();
                let old = IdLp::new(number(1)?, lamport(2)?);
                Some((lamport(0)?, (old.peer != 0).then_some(old)))
            });
            self.last = Some(Commit {
                peer: write.peer,
                lamports: change.lamport..change.lamport + change.len as Lamport,
                by: message["author"]
                    .as_str()
                    .and_then(|a| AuthorId::new(a).ok()),
                back: back.collect(),
            });
        }
        self.last.as_ref()
    }

    /// The write `write` is as good as.
    pub fn whose(&mut self, write: Option<Write>) -> Option<Write> {
        let mut write = write?;
        // (Each is as good as an earlier one; the bound is against a damaged file.)
        for _ in 0..1000 {
            let same = match self.layer.whose.same.get(&write) {
                Some(same) => *same,
                None if write.peer == self.layer.doc.peer_id() => break,
                None => match self.commit(write).and_then(|c| c.back.get(&write.lamport)) {
                    Some(same) => *same,
                    None => break,
                },
            };
            write = same?;
        }
        Some(write)
    }

    /// Who made `write`; `None` if it says nobody.
    pub fn author(&mut self, write: Write) -> Option<AuthorId> {
        self.commit(write)?.by.clone()
    }

    /// Whether `write` is somebody's who is not `me`, and whose. What BAE notes
    /// by itself is nobody's.
    pub fn theirs(&mut self, write: Option<Write>, me: &AuthorId) -> Option<Option<AuthorId>> {
        let write = self.whose(write)?;
        // (By one of the same name elsewhere, it is another's.)
        let here = write.peer == self.layer.doc.peer_id();
        let by = &self.commit(write)?.by;
        let ours = |by: &AuthorId| here && by == me || is_books(by);
        let ours = by.as_ref().is_some_and(ours);
        (!ours).then(|| by.clone())
    }
}

/// Of what BAE notes by itself.
pub(super) fn is_books(by: &AuthorId) -> bool {
    by.as_str() == AuthorId::system().as_str()
}

fn map_in(map: &LoroMap, key: &str) -> Option<LoroMap> {
    match map.get(key)? {
        ValueOrContainer::Container(Container::Map(map)) => Some(map),
        _ => None,
    }
}

/// Runs `write` on the entry `key` of `map` and notes the write it made.
pub(super) fn marked(
    marks: &mut Vec<Mark>,
    map: &LoroMap,
    key: &str,
    part: Part,
    write: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let entries = map.to_handler();
    let was = entries.get_last_write(key);
    write()?;
    let is = entries.get_last_write(key);
    if was != is {
        marks.push(Mark { part, was, is });
    }
    Ok(())
}

impl Sublayer {
    /// The map and the key of `part` of the prim `id`; `attr`: which attribute,
    /// or the key of the metadata.
    fn entry(&self, id: TreeID, attr: &str, part: Part) -> Option<(LoroMap, String)> {
        let key = match part {
            Part::Place => return None,
            Part::Meta => return Some((self.doc.get_map(META), attr.to_owned())),
            Part::Name => K_NAME,
            Part::Type => K_TYPE,
            Part::Specifier => K_SPEC,
            Part::References => K_REFS,
            Part::Value => K_VALUE,
            Part::Expression => K_EXPR,
            Part::Key(_) => K_KEYS,
        };
        let meta = self.tree.get_meta(id).ok()?;
        let of_attr = matches!(part, Part::Value | Part::Expression | Part::Key(_));
        if !of_attr {
            return Some((meta, key.to_owned()));
        }
        let attr = map_in(&map_in(&meta, K_ATTRS)?, attr)?;
        match part {
            Part::Key(at) => Some((map_in(&attr, K_KEYS)?, time_key(at))),
            _ => Some((attr, key.to_owned())),
        }
    }

    /// The write `part` is from now.
    pub(super) fn last_write(&self, id: TreeID, attr: &str, part: Part) -> Option<Write> {
        if part == Part::Place {
            return self.last_move(id);
        }
        let (map, key) = self.entry(id, attr, part)?;
        map.to_handler().get_last_write(&key)
    }

    /// The write that put the prim where it is (or away).
    pub(super) fn last_move(&self, id: TreeID) -> Option<Write> {
        self.tree.to_handler().get_last_move_idlp(&id)
    }

    /// Undo steps are gone: nothing they left needs to be known.
    pub(crate) fn forget_covered(&mut self) {
        self.whose.forget();
    }

    /// See [`Whose::is_plain`].
    pub(crate) fn nothing_covered(&self) -> bool {
        self.whose.is_plain()
    }

    /// Who of others than `me` has said something about the attribute since
    /// `since`.
    pub(crate) fn others_opinion(
        &self,
        path: &PrimPath,
        attr: &str,
        me: &AuthorId,
        since: Lamport,
    ) -> Option<Option<AuthorId>> {
        let (path, attr, spec) = (path.clone(), attr.to_owned(), None);
        let writes = self.writes_of(&Op::SetAttr { path, attr, spec });
        let mut reader = Reader::new(self);
        let mut new = writes.into_iter().filter_map(|(_, write)| write);
        new.find_map(|write| reader.theirs(Some(write).filter(|w| w.lamport > since), me))
    }

    /// The last write there is.
    pub(crate) fn latest(&self) -> Lamport {
        let ids = self.doc.oplog_frontiers();
        let of = |id: loro::ID| {
            let change = self.doc.get_change(id)?;
            Some(change.lamport + (id.counter - change.id.counter) as Lamport)
        };
        ids.iter().filter_map(of).max().unwrap_or(0)
    }

    /// Writes `part` once more as it is: Loro does nothing for a value that is
    /// there, but whose it is has changed.
    pub(super) fn write_again(&self, id: TreeID, attr: &str, part: Part) -> Result<()> {
        if let Some((map, key)) = self.entry(id, attr, part) {
            match map.get(&key) {
                Some(ValueOrContainer::Value(value)) => {
                    let value: LoroValue = value;
                    map.to_handler().insert_without_skipping(&key, value)?;
                }
                Some(_) => {}
                None => map.delete(&key)?,
            }
        }
        Ok(())
    }

    /// Siblings Loro gives new positions when something is put at `at`: it
    /// cannot go between two of the same one. That is nobody's move.
    pub(super) fn crowded(
        &self,
        parent: loro::TreeParentId,
        at: usize,
        moving: Option<TreeID>,
    ) -> Vec<(TreeID, Option<Write>)> {
        let others = self
            .child_ids(parent)
            .iter()
            .filter(|id| Some(**id) != moving);
        let mut others = others.skip(at.saturating_sub(1)).copied();
        let position = |id: TreeID| self.tree.fractional_index(id);
        if at == 0 {
            return Vec::new();
        }
        let Some(left) = others.next().and_then(position) else {
            return Vec::new();
        };
        others
            .take_while(|id| position(*id).as_ref() == Some(&left))
            .map(|id| (id, self.last_move(id)))
            .collect()
    }

    /// Those of [`Self::crowded`] that have another position now are where they were.
    pub(super) fn uncrowd(&mut self, before: Vec<(TreeID, Option<Write>)>) {
        for (id, was) in before {
            self.whose.bring(self.last_move(id), was);
        }
    }

    /// Who of others than `me` has, after `since`, made, changed or put
    /// something in the prim `top` (`removals`: or removed), not counting the
    /// prims `except`.
    pub(crate) fn others_work(
        &self,
        top: TreeID,
        me: &AuthorId,
        since: Lamport,
        except: &FxHashSet<TreeID>,
        removals: bool,
    ) -> Option<Option<AuthorId>> {
        let mut reader = Reader::new(self);
        let mut within = vec![top];
        while let Some(id) = within.pop() {
            if id != top && except.contains(&id) {
                continue;
            }
            within.extend_from_slice(self.child_ids(loro::TreeParentId::Node(id)));
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            let made = node.spec.specifier == Specifier::Def;
            let place = self.last_move(id);
            let place = place.filter(|write| made && write.lamport > since);
            if let Some(by) = reader.theirs(place, me) {
                return Some(by);
            }
            let Ok(meta) = self.tree.get_meta(id) else {
                continue;
            };
            let mut theirs = |map: &LoroMap, skip: &str| {
                let mut writes = map.to_handler().last_writes().into_iter();
                writes.find_map(|(key, write)| {
                    let counts = write.lamport > since
                        && *key != *skip
                        && (removals || map.get(&key).is_some());
                    reader.theirs(Some(write).filter(|_| counts), me)
                })
            };
            if made && let Some(by) = theirs(&meta, K_ATTRS) {
                return Some(by);
            }
            let Some(attrs) = map_in(&meta, K_ATTRS) else {
                continue;
            };
            for attr in attrs.keys() {
                let Some(attr) = map_in(&attrs, &attr) else {
                    continue;
                };
                let keys = map_in(&attr, K_KEYS);
                let by = theirs(&attr, K_KEYS).or_else(|| theirs(&keys?, ""));
                if by.is_some() {
                    return by;
                }
            }
        }
        None
    }

    /// The prims `top` and what is in it go by (a layer's parent, source, matte ...).
    pub(crate) fn refers_to(&self, top: TreeID) -> Vec<PrimPath> {
        let within = self.subtree_ids(top).into_iter();
        let nodes = within.filter_map(|id| self.nodes.get(&id));
        let mut all = Vec::new();
        for node in nodes {
            for (_, spec) in &node.spec.attrs {
                if let Some(Value::PrimRef(of)) = &spec.value {
                    all.push(of.clone());
                }
            }
            let references = node.spec.references.iter();
            all.extend(
                references
                    .filter(|r| r.project.is_none())
                    .map(|r| r.prim.clone()),
            );
        }
        all
    }

    /// Which of `prims` something of others than `me`, not in it, goes by
    /// ([`Self::refers_to`]) since `since`, and whose that is. One goes by a path:
    /// when two make the same name at once, theirs may be of the other prim.
    pub(crate) fn others_use(
        &self,
        prims: &FxHashMap<PrimPath, (&SublayerId, TreeID)>,
        me: &AuthorId,
        since: Lamport,
    ) -> Vec<(PrimPath, Option<AuthorId>)> {
        let mut reader = Reader::new(self);
        let mut used = Vec::new();
        for (id, node) in &self.nodes {
            let mut uses = |of: &PrimPath, attr: &str, part: Part| {
                let of = of.self_and_ancestors().find_map(|p| prims.get_key_value(p));
                let of = of.filter(|(of, _)| !of.is_prefix_of(&node.path));
                let Some((of, (layer, made))) = of else {
                    return;
                };
                let write = self.last_write(*id, attr, part);
                let write = write.filter(|w| w.lamport > since);
                let Some(by) = reader.theirs(write, me) else {
                    return;
                };
                if **layer != self.id || write.is_some_and(|w| self.knew(w, *made)) {
                    used.push((of.clone(), by));
                }
            };
            for (attr, spec) in &node.spec.attrs {
                if let Some(Value::PrimRef(of)) = &spec.value {
                    uses(of, attr, Part::Value);
                }
            }
            for of in node.spec.references.iter().filter(|r| r.project.is_none()) {
                uses(&of.prim, "", Part::References);
            }
        }
        used
    }

    /// Whether who made `write` had the prim `made` in the project then.
    fn knew(&self, write: Write, made: TreeID) -> bool {
        let Some(change) = self.doc.inner().get_change_of(write) else {
            return true;
        };
        let before = self.doc.frontiers_to_vv(&change.deps);
        change.id.peer == made.peer || before.is_none_or(|vv| vv.includes_id(made.id()))
    }

    /// `old` of `spot`, or what there is instead of it by now, and the write that is.
    pub(super) fn or_instead(
        &mut self,
        (id, attr, part): (TreeID, &str, Part),
        mut old: Old,
        mut was: Option<Write>,
    ) -> (Old, Option<Write>) {
        // (Bounded like `Reader::whose`.)
        for _ in 0..1000 {
            let spot = (id, attr.to_owned(), part, Reader::new(self).whose(was));
            let Some((instead, write)) = self.whose.instead.get(&spot).cloned() else {
                break;
            };
            self.whose.held.insert(spot, old);
            (old, was) = (instead, write);
        }
        (old, was)
    }

    /// The parts of `revert` were not taken back: something else covers them.
    pub(super) fn covered(&mut self, id: TreeID, attr: &str, revert: &Revert) {
        let Act::Do(op) = &revert.act else {
            return;
        };
        for mark in &revert.marks {
            let Some(old) = Old::of(op, mark.part) else {
                continue;
            };
            let mut reader = Reader::new(self);
            let (is, was) = (reader.whose(mark.is), reader.whose(mark.was));
            let spot = |write| (id, attr.to_owned(), mark.part, write);
            let instead = &mut self.whose.instead;
            if instead.get(&spot(was)).is_some_and(|(_, w)| *w == is) {
                instead.remove(&spot(was));
            }
            instead.insert(spot(is), (old, was));
        }
    }

    /// The step of `revert`, not taken back before, is done again: what covers
    /// it covers it again. If nothing does by now, it is there again.
    pub(crate) fn uncovered(&mut self, revert: &Revert) -> Result<Vec<Change>> {
        let mut changes = Vec::new();
        let (Act::Do(op), Some(id)) = (&revert.act, revert.node) else {
            return Ok(changes);
        };
        let (Some(attr), Some(path)) = (attr_of(op), self.node_path(id).cloned()) else {
            return Ok(changes);
        };
        for mark in &revert.marks {
            let is = Reader::new(self).whose(mark.is);
            let spot = (id, attr.to_owned(), mark.part, is);
            let Some((old, was)) = self.whose.instead.get(&spot).cloned() else {
                continue;
            };
            let (_, end) = self.or_instead((id, attr, mark.part), old, was);
            self.whose.instead.remove(&spot);
            let mut reader = Reader::new(self);
            let now = self.last_write(id, attr, mark.part);
            if reader.whose(now) == reader.whose(end)
                && let Some(held) = self.whose.held.remove(&spot)
            {
                let mut spec = self.attr(&path, attr).cloned().unwrap_or_default();
                held.put(&mut spec);
                let applied = self.apply(&Op::SetAttr {
                    path: path.clone(),
                    attr: attr.to_owned(),
                    spec: Some(spec),
                })?;
                changes.extend(applied.changes);
                self.settle_mark(id, attr, mark.part, now, mark.is)?;
            }
        }
        Ok(changes)
    }

    /// `part` was written, or should have been (`before`: the write it was
    /// from), and is as good as `old` now.
    pub(super) fn settle_mark(
        &mut self,
        id: TreeID,
        attr: &str,
        part: Part,
        before: Option<Write>,
        old: Option<Write>,
    ) -> Result<()> {
        if self.last_write(id, attr, part) == before {
            self.write_again(id, attr, part)?;
        }
        self.whose.bring(self.last_write(id, attr, part), old);
        Ok(())
    }
}

/// The attribute (or the entry of the metadata) `op` writes.
pub(super) fn attr_of(op: &Op) -> Option<&str> {
    match op {
        Op::SetValue { attr, .. }
        | Op::SetKeyframe { attr, .. }
        | Op::RemoveKeyframe { attr, .. }
        | Op::SetExpression { attr, .. }
        | Op::SetAttr { attr, .. } => Some(attr),
        Op::SetMeta { key, .. } => Some(key),
        _ => None,
    }
}
