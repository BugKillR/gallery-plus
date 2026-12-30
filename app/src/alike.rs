//! Which faces belong to the same person. Groups of faces are compared as a whole: among many faces there are always a few that happen to look
//! like somebody else's, in the same light or from the same side, and going by those would sooner or later put everybody together.

use crate::faces::Look;
use crate::people::Who;
use std::collections::HashSet;

/// How alike two groups of this many faces have to be on average to be the same person. A few faces say less than many, so they have to be more alike.
pub fn enough(one: usize, other: usize) -> f32 { 0.32 + 0.09 * (1.0 / (one as f32).sqrt() + 1.0 / (other as f32).sqrt()) }

/// The same for a face that isn't clear, and a group of clear ones. It also has to be this much more like them than like anybody else.
/// Few of them say little, above all from the side or with something in front of the face.
pub fn enough_for_unclear(faces: usize) -> f32 { 0.36 + 0.16 / (faces as f32).sqrt() }
pub const AHEAD: f32 = 0.04;
/// How many clear faces such a group has at least.
pub const SEVERAL: usize = 3;

/// How alike somebody the user named and a group or a face have to be if an older version took it for them. That and this together are enough.
pub const AS_BEFORE: f32 = 0.25;

/// Faces that belong together.
#[derive(Clone)]
pub struct Group {
    sum: [f32; 128], pub faces: usize, pub members: Vec<usize>, photos: HashSet<usize>,
    /// Who it is if the user said something about them, and who it isn't. Two of those never become one.
    pub said: Option<Who>, not: Vec<Who>,
}

impl Group {
    pub fn new(said: Option<Who>) -> Group { Group { sum: [0.0; 128], faces: 0, members: Vec::new(), photos: HashSet::new(), said, not: Vec::new() } }

    /// Somebody of whom only this is known, but from many faces: what they have in common. Single ones are less like it.
    pub fn remembered(who: Who, look: &Look) -> Group {
        let mut group = Group::new(Some(who));
        group.add(look);
        for part in &mut group.sum { *part *= MIDDLE * MANY as f32; }
        group.faces = MANY;
        group
    }

    pub fn add(&mut self, look: &Look) { for (sum, part) in self.sum.iter_mut().zip(look.parts()) { *sum += part; } self.faces += 1; }

    /// Notes that they are in a photo, and who they aren't.
    pub fn is_in(&mut self, photo: usize, not: &[Who]) { self.photos.insert(photo); self.not.extend(not); }

    /// How alike the faces of the two are on average.
    pub fn alike(&self, other: &Group) -> f32 { dot(&self.sum, &other.sum) / (self.faces * other.faces).max(1) as f32 }
    pub fn like(&self, look: &[f32; 128]) -> f32 { dot(&self.sum, look) / self.faces.max(1) as f32 }

    /// Two people in one photo are two people, and so are two about whom the user said something.
    pub fn may_be(&self, other: &Group) -> bool {
        !(self.said.is_some() && other.said.is_some()) && !other.said.is_some_and(|who| self.not.contains(&who)) && !self.said.is_some_and(|who| other.not.contains(&who)) && self.photos.is_disjoint(&other.photos)
    }
    pub fn may_have(&self, photo: usize, not: &[Who]) -> bool { !self.photos.contains(&photo) && !self.said.is_some_and(|who| not.contains(&who)) }

    pub fn take(&mut self, other: Group) {
        for (sum, part) in self.sum.iter_mut().zip(&other.sum) { *sum += part; }
        self.faces += other.faces;
        self.members.extend(other.members);
        self.photos.extend(other.photos);
        self.said = self.said.or(other.said);
        self.not.extend(other.not);
    }
}

/// What the middle of many faces of somebody and one more of them have in common, and how many faces that stands for.
pub const MIDDLE: f32 = 0.7;
pub const MANY: usize = 25;

fn dot(one: &[f32; 128], other: &[f32; 128]) -> f32 {
    let mut sums = [0.0f32; 8];
    for (one, other) in one.as_chunks::<8>().0.iter().zip(other.as_chunks::<8>().0) { for i in 0..8 { sums[i] += one[i] * other[i]; } }
    sums.iter().sum()
}

/// Makes one group of the two that fit best, again and again, until no two are alike enough any more.
/// `strict` is what a likeness has to be that would be enough otherwise.
pub fn put_together(mut groups: Vec<Group>, strict: &dyn Fn(f32) -> f32) -> Vec<Group> {
    // How much more alike two are than they have to be, if that is more than this.
    let fit = |one: &Group, other: &Group, than: f32| Some(one.alike(other) - strict(enough(one.faces, other.faces))).filter(|by| *by >= 0.0 && *by > than && one.may_be(other));
    // The best one for each.
    let mut best: Vec<Option<(f32, usize)>> = vec![None; groups.len()];
    let than = |best: &Option<(f32, usize)>| best.map_or(-1.0, |best| best.0);
    for i in 0..groups.len() { for j in i + 1..groups.len() {
        if let Some(by) = fit(&groups[i], &groups[j], than(&best[i]).min(than(&best[j]))) {
            for (one, other) in [(i, j), (j, i)] { if by > than(&best[one]) { best[one] = Some((by, other)); } }
        }
    } }
    while let Some((i, (_, j))) = best.iter().enumerate().filter_map(|(i, best)| Some((i, (*best)?))).max_by(|one, other| one.1.0.total_cmp(&other.1.0)) {
        let gone = std::mem::replace(&mut groups[j], Group::new(None));
        groups[i].take(gone);
        // Whoever fitted one of the two has to look again.
        let again: Vec<usize> = (0..groups.len()).filter(|&k| k == i || k == j || best[k].is_some_and(|(_, with)| with == i || with == j)).collect();
        for &k in &again { best[k] = None; }
        for k in again { if groups[k].faces > 0 { for other in 0..groups.len() {
            if other == k || groups[other].faces == 0 { continue; }
            if let Some(by) = fit(&groups[k], &groups[other], than(&best[k]).min(than(&best[other]))) {
                if by > than(&best[k]) { best[k] = Some((by, other)); }
                if by > than(&best[other]) { best[other] = Some((by, k)); }
            }
        } } }
    }
    groups.retain(|group| group.faces > 0);
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::Random;

    #[test]
    fn a_few_faces_in_between_dont_put_two_people_together() {
        let mut random = Random(3);
        let mut any = || -> [f32; 128] { let one: [f32; 128] = std::array::from_fn(|_| random.next(2001) as f32 / 1000.0 - 1.0); let length = dot(&one, &one).sqrt(); one.map(|part| part / length) };
        let (one, other) = (any(), any());
        let mut groups = Vec::new();
        let mut add = |one_share: f32, other_share: f32, photo: usize, members: usize| {
            let own = any();
            let look = Look::of(&std::array::from_fn::<f32, 128, _>(|i| one[i] * one_share + other[i] * other_share + own[i] * 0.65));
            let mut group = Group::new(None);
            group.add(&look);
            group.is_in(photo, &[]);
            group.members.push(members);
            groups.push(group);
        };
        for i in 0..40 { add(0.75, 0.0, i, 0); }
        for i in 40..80 { add(0.0, 0.75, i, 1); }
        // These look a little like both.
        for i in 80..86 { add(0.55, 0.5, i, 2); }
        let groups = put_together(groups, &|alike| alike);
        assert!(groups.iter().all(|group| !(group.members.contains(&0) && group.members.contains(&1))));
        for who in [0, 1] { assert!(groups.iter().any(|group| group.members.iter().filter(|member| **member == who).count() == 40), "{:?}", groups.iter().map(|group| group.faces).collect::<Vec<_>>()); }
    }

    #[test]
    fn two_in_one_photo_are_two() {
        let look = Look::of(&std::array::from_fn::<f32, 128, _>(|i| i as f32 - 60.0));
        let one = |said: Option<Who>, photo: usize, not: &[Who]| { let mut group = Group::new(said); group.add(&look); group.is_in(photo, not); group };
        let count = |groups: Vec<Group>| put_together(groups, &|alike| alike).len();
        assert_eq!(count(vec![one(None, 1, &[]), one(None, 2, &[]), one(Some(7), 3, &[])]), 1);
        assert_eq!(count(vec![one(None, 1, &[]), one(None, 1, &[])]), 2);
        assert_eq!(count(vec![one(Some(7), 1, &[]), one(Some(8), 2, &[])]), 2, "two the user knows");
        assert_eq!(count(vec![one(Some(7), 1, &[]), one(None, 2, &[7])]), 2, "somebody the user said it isn't");
    }
}
