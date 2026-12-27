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

/// The writes the parts of something are from.
pub(crate) type Writes = Vec<(Part, Option<Write>)>;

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
    /// Of several authors in this program, whose steps on one part are undone
    /// and done again in any order: it is always as if those undone had not
    /// been, and the others in the order they were made.
    turns: Turns,
    /// The last write there is; `None`: to be looked up.
    pub until: Option<Lamport>,
    /// Nodes of an empty `over` that is gone, and the ones about the same prim now.
    stands: FxHashMap<TreeID, TreeID>,
}

/// See [`Whose::turns`].
#[derive(Default)]
struct Turns {
    /// The writes of undone steps.
    gone: FxHashSet<Spot>,
    /// What was there before a step's write.
    under: FxHashMap<Spot, (Old, Option<Write>)>,
    /// A step that was done again under a later one: what it wrote, on what.
    over: FxHashMap<Spot, (Old, Option<Write>)>,
    /// What a write was, where something else covered it.
    held: FxHashMap<Spot, Old>,
}

impl Turns {
    /// What there is where `old`, by the write `was`, is to be.
    fn settle(&mut self, spot: Spot, mut old: Old) -> (Old, Option<Write>) {
        let mut at = spot;
        // (They go round only in a damaged file.)
        for _ in 0..1000 {
            let under = self.gone.contains(&at).then(|| self.under.get(&at));
            let Some((next, write)) = under.flatten().or_else(|| self.over.get(&at)).cloned()
            else {
                break;
            };
            let there = (at.0, at.1.clone(), at.2, write);
            self.held.insert(at, old);
            (old, at) = (next, there);
        }
        (old, at.3)
    }

    /// Where `write` hangs over another no more.
    fn unhang(&mut self, spot: &Spot) {
        let on = self.over.iter().find(|(on, (_, write))| {
            (on.0, &on.1, on.2, *write) == (spot.0, &spot.1, spot.2, spot.3)
        });
        let Some(on) = on.map(|(on, _)| on.clone()) else {
            return;
        };
        match self.over.remove(spot) {
            Some(next) => _ = self.over.insert(on, next),
            None => _ = self.over.remove(&on),
        }
    }

    /// The step of `spot`, which wrote `value`, was done again on `on`, under a
    /// later one.
    fn hang(&mut self, spot: Spot, value: Old, on: Spot) {
        let later = |write: Option<Write>| write.map(|w| (w.lamport, w.peer));
        let mut at = on;
        for _ in 0..1000 {
            match self.over.get(&at) {
                Some((_, next)) if later(*next) < later(spot.3) => at.3 = *next,
                _ => break,
            }
        }
        if at == spot {
            return;
        }
        let write = spot.3;
        if let Some(next) = self.over.insert(at, (value, write)) {
            self.over.insert(spot, next);
        }
    }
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

    /// `message` of a commit, with what it brings back; `me`: of others' only.
    pub fn told(&mut self, message: &str, me: Option<u64>) -> Option<String> {
        if self.fresh.is_empty() && self.revived.is_empty() {
            return None;
        }
        let mut fresh = std::mem::take(&mut self.fresh);
        let revived = std::mem::take(&mut self.revived);
        if let Some(me) = me {
            fresh.retain(|_, old| old.is_some_and(|w| w.peer != me));
        }
        if fresh.len() > TOLD {
            fresh.clear();
        }
        if fresh.is_empty() && revived.is_empty() {
            return None;
        }
        // (Into the object `message` is, without reading it.)
        let mut told = message.strip_suffix('}')?.to_owned();
        let back = fresh.into_iter().map(|(at, old)| {
            let old = old.unwrap_or(IdLp::new(0, 0));
            format!("[{at},{},{}]", old.peer, old.lamport)
        });
        let back: Vec<String> = back.collect();
        told += &format!(",\"{K_BACK}\":[{}]", back.join(","));
        if !revived.is_empty() {
            let revived: Vec<String> = revived.iter().map(u32::to_string).collect();
            told += &format!(",\"{K_REVIVED}\":[{}]", revived.join(","));
        }
        told.push('}');
        Some(told)
    }

    /// `write` brought back a deleted prim, put there by `old`.
    pub fn revive(&mut self, write: Option<Write>, old: Option<Write>) {
        self.bring(write, old);
        self.revived.extend(write.map(|w| w.lamport));
    }

    pub fn forget(&mut self) {
        self.turns = Turns::default();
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

    /// [`Self::theirs`] of what was written after `since`. (What was there before
    /// and was put back since is from before.)
    fn theirs_since(
        &mut self,
        write: Option<Write>,
        me: &AuthorId,
        since: Lamport,
    ) -> Option<Option<AuthorId>> {
        let write = self.whose(write.filter(|w| w.lamport > since))?;
        self.theirs(Some(write).filter(|w| w.lamport > since), me)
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
pub(crate) fn is_books(by: &AuthorId) -> bool {
    by.as_str() == AuthorId::system().as_str()
}

fn map_in(map: &LoroMap, key: &str) -> Option<LoroMap> {
    match map.get(key)? {
        ValueOrContainer::Container(Container::Map(map)) => Some(map),
        _ => None,
    }
}

/// Sets the entry of `map` and notes the write that makes.
pub(super) fn marked(
    marks: &mut Vec<Mark>,
    map: &LoroMap,
    (key, part): (&str, Part),
    value: Option<impl Into<LoroValue>>,
) -> Result<()> {
    let wrote = map.to_handler();
    let wrote = wrote.set_marked(key, value.map(Into::into), false)?;
    marks.extend(wrote.map(|(was, is)| Mark {
        part,
        was,
        is: Some(is),
    }));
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
        new.find_map(|write| reader.theirs_since(Some(write), me, since))
    }

    /// [`Self::latest`] of a sublayer whose steps are all told ([`Self::commit`]).
    pub(crate) fn until(&mut self) -> Lamport {
        match self.whose.until {
            Some(until) => until,
            None => *self.whose.until.insert(self.latest()),
        }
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
    /// there, but whose it is has changed. The write that made.
    pub(super) fn write_again(&self, id: TreeID, attr: &str, part: Part) -> Result<Option<Write>> {
        let Some((map, key)) = self.entry(id, attr, part) else {
            return Ok(None);
        };
        let value = match map.get(&key) {
            Some(ValueOrContainer::Value(value)) => Some(value),
            Some(_) => return Ok(None),
            None => None,
        };
        let wrote = map.to_handler().set_marked(&key, value, true)?;
        Ok(wrote.map(|(_, is)| is))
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
            let place = place.filter(|_| made);
            if let Some(by) = reader.theirs_since(place, me, since) {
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
                    let theirs = || reader.theirs_since(Some(write), me, since);
                    counts.then(theirs).flatten()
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
                let Some(by) = reader.theirs_since(write, me, since) else {
                    return;
                };
                let write = reader.whose(write);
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

    /// `old`, by the write `was`, or what there is instead of it by now, and
    /// the write that is.
    pub(super) fn settled(
        &mut self,
        (id, attr, part): (TreeID, &str, Part),
        old: Old,
        was: Option<Write>,
    ) -> (Old, Option<Write>) {
        let turns = &self.whose.turns;
        if turns.gone.is_empty() && turns.over.is_empty() {
            return (old, was);
        }
        let spot = (id, attr.to_owned(), part, Reader::new(self).whose(was));
        self.whose.turns.settle(spot, old)
    }

    /// See [`Whose::turns`]: nothing is out of turn.
    pub(crate) fn in_turn(&self) -> bool {
        self.whose.turns.gone.is_empty() && self.whose.turns.over.is_empty()
    }

    /// Undo steps are gone: nothing about them needs to be known.
    pub(crate) fn forget_turns(&mut self) {
        self.whose.forget();
    }

    /// The step of `revert` is undone (or done again), also where something
    /// `covers` what it wrote.
    pub(super) fn turned(&mut self, id: TreeID, attr: &str, revert: &Revert, covers: bool) {
        let Act::Do(op) = &revert.act else {
            return;
        };
        for mark in &revert.marks {
            let Some(old) = Old::of(op, mark.part) else {
                continue;
            };
            let mut reader = Reader::new(self);
            let spot = |write| (id, attr.to_owned(), mark.part, write);
            let is = spot(reader.whose(mark.is));
            let was = spot(reader.whose(mark.was));
            let turns = &mut self.whose.turns;
            if !revert.again {
                turns.unhang(&is);
                turns.under.insert(is.clone(), (old, was.3));
                turns.gone.insert(is);
                continue;
            }
            turns.gone.remove(&was);
            if covers {
                // (On what is under it now.)
                let mut on = is;
                for _ in 0..1000 {
                    match turns.under.get(&on).filter(|_| turns.gone.contains(&on)) {
                        Some((_, write)) => on.3 = *write,
                        None => break,
                    }
                }
                turns.hang(was, old, on);
            }
        }
    }

    /// `revert` was left when its step was undone (or done again); now that is
    /// done again (or undone). What the step wrote is there again if nothing
    /// covers it by now (or gone, if what covered it is).
    pub(crate) fn turned_back(&mut self, revert: &Revert) -> Result<Vec<Change>> {
        let mut changes = Vec::new();
        let (Act::Do(op), Some(id)) = (&revert.act, revert.node) else {
            return Ok(changes);
        };
        let (Some(attr), Some(path)) = (attr_of(op), self.node_path(id).cloned()) else {
            return Ok(changes);
        };
        for mark in &revert.marks {
            let step = if revert.again { mark.was } else { mark.is };
            let mut reader = Reader::new(self);
            let now = reader.whose(self.last_write(id, attr, mark.part));
            let spot = (id, attr.to_owned(), mark.part, reader.whose(step));
            let turns = &mut self.whose.turns;
            let Some((old, was)) = turns.under.get(&spot).cloned() else {
                continue;
            };
            // What is to be there, by which write, if `on` is there now.
            let under = (id, attr.to_owned(), mark.part, was);
            let (value, write, on) = match revert.again {
                true => {
                    turns.unhang(&spot);
                    turns.gone.insert(spot.clone());
                    let (value, write) = turns.settle(under, old);
                    (value, write, spot.3)
                }
                false => {
                    turns.gone.remove(&spot);
                    let Some(held) = turns.held.get(&spot).cloned() else {
                        continue;
                    };
                    (held, spot.3, turns.settle(under, old).1)
                }
            };
            if now != on {
                if !revert.again {
                    // (What covers it may have come when it was gone.)
                    turns.hang(spot, value, (id, attr.to_owned(), mark.part, on));
                }
                continue;
            }
            let mut spec = self.attr(&path, attr).cloned().unwrap_or_default();
            value.put(&mut spec);
            let applied = self.apply(&Op::SetAttr {
                path: path.clone(),
                attr: attr.to_owned(),
                spec: Some(spec),
            })?;
            changes.extend(applied.changes);
            let there = [Mark {
                was: write,
                ..*mark
            }];
            self.settle_marks(id, attr, &there, &applied.marks)?;
            self.whose.until = None;
        }
        Ok(changes)
    }

    /// The parts of `marks` are as they were before their step again, by the
    /// writes of `wrote`, and as good as those they were from then.
    pub(super) fn settle_marks(
        &mut self,
        id: TreeID,
        attr: &str,
        marks: &[Mark],
        wrote: &[Mark],
    ) -> Result<()> {
        for mark in marks {
            let write = match wrote.iter().find(|w| w.part == mark.part) {
                Some(wrote) => wrote.is,
                // (Where it is already, nothing moves it.)
                None if mark.part == Part::Place => None,
                None => {
                    self.whose.until = None;
                    self.write_again(id, attr, mark.part)?
                }
            };
            self.whose.bring(write, mark.was);
        }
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
