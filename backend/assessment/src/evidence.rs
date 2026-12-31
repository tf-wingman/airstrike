//! Deterministic reading assignments. Select user-facing operations before
//! support code and spread a limited number of turns across components.

use crate::{ASSESSMENT_PATH, Assessment};
use airstrike_discovery::{Inventory, excerpt};
use airstrike_harness::Stage;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const MAX_FILES: usize = 18;
const MAX_ENTRIES: usize = 64;
const SOURCE_BYTES: usize = 88_000;
const LINE_OVERHEAD: usize = 12;

/// Each candidate belongs to one assignment. Entries are indices into the
/// surface list for blind scans and the test list for authorized test scans.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Batch {
    pub paths: Vec<String>,
    pub entries: Vec<usize>,
}

/// A numbered excerpt omits blank, redacted and unselected lines. References
/// are validated against these exact locations, not all lines in the file.
#[derive(Debug, Serialize)]
pub struct Extract {
    pub path: String,
    pub lines: BTreeMap<usize, String>,
    pub partial: bool,
    // First omitted source line after a visible declaration, before the
    // next one. Only selected offers enter an agent assignment.
    #[serde(skip)]
    pub(crate) continuations: BTreeMap<usize, String>,
}

impl Extract {
    fn bytes(&self) -> usize {
        self.lines.values().map(|s| s.len() + LINE_OVERHEAD).sum()
    }

    fn locate_continuations(&mut self, index: &Inventory, lines: &[&str]) {
        let declarations: BTreeMap<_, _> = index
            .symbols
            .iter()
            .filter(|s| s.path == self.path && (1..=lines.len()).contains(&s.line))
            .map(|s| (s.line, &s.name))
            .collect();
        let mut end = lines.len();
        for (start, name) in declarations.into_iter().rev() {
            if self.lines.contains_key(&start)
                && let Some(n) = (start + 1..=end)
                    .find(|n| !lines[n - 1].trim().is_empty() && !self.lines.contains_key(n))
            {
                self.continuations.insert(n, name.clone());
            }
            end = start - 1;
        }
    }
}

/// Discovery sorts the inventory by path. The numbered excerpt may be
/// smaller after removing blank lines and withheld content.
fn estimated_bytes(index: &Inventory, path: &str) -> usize {
    index
        .files
        .binary_search_by(|f| f.path.as_str().cmp(path))
        .map_or(0, |i| {
            let file = &index.files[i];
            file.bytes + file.lines * LINE_OVERHEAD
        })
}

pub fn current_assessment(ctx: &Stage) -> Result<Assessment> {
    let assessment: Assessment = ctx.json(ASSESSMENT_PATH)?;
    ensure!(
        assessment.schema_version == 1 && assessment.source_revision == ctx.project.source_revision,
        "The assessment belongs to another source revision."
    );
    Ok(assessment)
}

/// Check each citation against the fresh scan, including references used
/// only to establish that an area answer shares a file with a task.
fn location<'a>(index: &'a Inventory, citation: &str) -> Option<(&'a str, usize)> {
    let (path, number) = citation.rsplit_once(':')?;
    if matches!(path, "input" | "notes" | "targets") {
        return None;
    }
    let i = index
        .files
        .binary_search_by(|f| f.path.as_str().cmp(path))
        .ok()?;
    let file = &index.files[i];
    let line = number.parse().ok()?;
    (file.kind != "test" && (1..=file.lines).contains(&line)).then_some((&file.path, line))
}

/// Prefer task answers, then follow an area citation to a new file only
/// when the task shares its question and at least one cited source file.
/// Take at most one new location per contributing answer within the byte budget.
pub fn add_task_sources<'a, 'b>(
    index: &'a Inventory,
    assessment: &Assessment,
    tasks: impl Iterator<Item = &'b str>,
    anchors: &mut BTreeMap<&'a str, BTreeSet<usize>>,
) {
    let tasks: BTreeSet<_> = tasks.collect();
    let assigned: Vec<_> = assessment
        .operations
        .iter()
        .filter(|op| op.id != "product" && tasks.contains(op.id.as_str()))
        .collect();
    let max_paths = anchors.len() + 4;
    let mut extra_lines = 12;
    for area in [false, true] {
        for answer in &assessment.answers {
            if !answer.question_id.starts_with('Q')
                || answer.status == "inapplicable"
                || matches!(answer.subject.as_str(), "" | "product")
            {
                continue;
            }
            // Combining area answers for display cannot create a link between
            // files that came from independent workers.
            let groups = if area && !answer.citation_groups.is_empty() {
                answer.citation_groups.as_slice()
            } else {
                std::slice::from_ref(&answer.evidence)
            };
            for citations in groups {
                let sources = || citations.iter().filter_map(|c| location(index, c));
                let relevant = assigned.iter().any(|op| {
                    if !op.questions.contains(&answer.question_id) {
                        return false;
                    }
                    if !area {
                        return answer.subject == op.id;
                    }
                    answer.subject == op.area
                        && op
                            .evidence
                            .iter()
                            .filter_map(|c| location(index, c))
                            .any(|(file, _)| sources().any(|(path, _)| path == file))
                });
                if !relevant {
                    continue;
                }
                let candidate = sources()
                    .filter(|(path, line)| match anchors.get(path) {
                        Some(lines) => !area && !lines.contains(line),
                        None => anchors.len() < max_paths,
                    })
                    .min_by_key(|(path, _)| anchors.contains_key(path));
                if let Some((path, line)) = candidate {
                    anchors.entry(path).or_default().insert(line);
                    extra_lines -= 1;
                    if extra_lines == 0 {
                        return;
                    }
                }
            }
        }
    }
}

fn component(path: &str) -> &str {
    let mut parts = path.split('/');
    let top = parts.next().unwrap_or_default();
    match parts.next() {
        Some(next) if parts.next().is_some() => &path[..top.len() + 1 + next.len()],
        Some(_) => top,
        None => ".",
    }
}

/// Return all batches in priority order. The caller must record any batches
/// left after the turn budget, including the IDs the model never saw.
pub fn batches(index: &Inventory) -> Vec<Batch> {
    let mut candidates = BTreeMap::<&str, Vec<usize>>::new();
    if index.blind {
        for (i, s) in index.surfaces.iter().enumerate() {
            candidates.entry(&s.path).or_default().push(i);
        }
    } else {
        for (i, t) in index.tests.iter().enumerate() {
            candidates.entry(&t.path).or_default().push(i);
        }
    }
    let mut queue = Vec::new();
    for f in &index.files {
        let entries = candidates.remove(f.path.as_str()).unwrap_or_default();
        let priority = if !index.blind {
            if !entries.is_empty() {
                0
            } else if f.kind == "test" {
                1
            } else {
                continue;
            }
        } else if entries.iter().any(|&i| {
            matches!(
                index.surfaces[i].kind.as_str(),
                "command"
                    | "route"
                    | "screen"
                    | "action"
                    | "event"
                    | "job"
                    | "entrypoint"
                    | "interface"
            )
        }) {
            0
        } else if !entries.is_empty() {
            1
        } else if f.kind == "source" || f.kind == "script" {
            2
        } else {
            3
        };
        if entries.is_empty() {
            queue.push((priority, &f.path, Vec::new()));
        } else {
            for ids in entries.chunks(MAX_ENTRIES) {
                queue.push((priority, &f.path, ids.to_vec()));
            }
        }
    }
    queue.sort_by_key(|(priority, path, _)| (*priority, *path));
    let mut areas = BTreeMap::<(usize, &str), Vec<Batch>>::new();
    for (priority, path, entries) in queue {
        let area = areas.entry((priority, component(path))).or_default();
        if area.last().is_none_or(|b| {
            b.paths.len() >= MAX_FILES || b.entries.len() + entries.len() > MAX_ENTRIES
        }) {
            area.push(Batch::default());
        }
        let batch = area.last_mut().unwrap();
        batch.paths.push(path.clone());
        batch.entries.extend(entries);
    }
    // Rotate components inside a priority tier. A project with many manual
    // sections must not displace the second batch of public commands.
    let mut ordered = BTreeMap::new();
    for ((priority, area), work) in areas {
        for (round, batch) in work.into_iter().enumerate() {
            ordered.insert((priority, round, area), batch);
        }
    }
    // Combine small slices so a single-file directory does not consume a turn.
    let mut batches: Vec<Batch> = Vec::new();
    for batch in ordered.into_values() {
        match batches.last_mut() {
            Some(last)
                if last.paths.len() + batch.paths.len() <= MAX_FILES
                    && last.entries.len() + batch.entries.len() <= MAX_ENTRIES =>
            {
                last.paths.extend(batch.paths);
                last.entries.extend(batch.entries);
            }
            _ => batches.push(batch),
        }
    }
    batches
}

/// Keep the original first pass intact under tight limits. When definitions
/// are available, leave room for one follow-up per review before splitting.
pub(crate) fn product_batches(index: &Inventory, turns: usize) -> Vec<Batch> {
    let work = batches(index);
    let reviews = if index.symbols.is_empty() {
        turns
    } else {
        turns / 2
    };
    let mut spare = reviews.saturating_sub(work.len());
    if !index.blind || spare == 0 {
        return work;
    }
    let mut groups = Vec::new();
    for batch in work {
        if spare == 0 || batch.paths.len() == 1 {
            groups.push(batch);
            continue;
        }
        let mut group = Batch::default();
        let mut bytes = 0;
        // Entries follow the path order within this batch. A file with more
        // than MAX_ENTRIES surfaces already has separate assignments.
        let mut entries = batch.entries.into_iter().peekable();
        for path in batch.paths {
            let size = estimated_bytes(index, &path);
            if spare > 0 && !group.paths.is_empty() && bytes + size > SOURCE_BYTES {
                groups.push(std::mem::take(&mut group));
                spare -= 1;
                bytes = 0;
            }
            while let Some(i) = entries.next_if(|&i| index.surfaces[i].path == path) {
                group.entries.push(i);
            }
            group.paths.push(path);
            bytes += size;
        }
        debug_assert!(entries.next().is_none());
        groups.push(group);
    }
    groups
}

impl Batch {
    /// Read short product files first so longer ones share the remaining
    /// allowance. Return excerpts in the original assignment order.
    pub fn extract(&self, root: &Path, index: &Inventory) -> Result<Vec<Extract>> {
        let mut refs = BTreeMap::<&str, Vec<usize>>::new();
        for &i in &self.entries {
            let (path, line) = if index.blind {
                let s = index.surfaces.get(i).context("Unassigned surface")?;
                (s.path.as_str(), s.line)
            } else {
                let t = index.tests.get(i).context("Unassigned test")?;
                (t.path.as_str(), t.line)
            };
            refs.entry(path).or_default().push(line);
        }
        let mut paths: Vec<_> = self.paths.iter().enumerate().collect();
        if index.blind {
            paths.sort_by_cached_key(|(_, path)| estimated_bytes(index, path));
        }
        let mut left = SOURCE_BYTES;
        let mut result = Vec::new();
        for (ordinal, path) in paths {
            let anchors = refs.remove(path.as_str()).unwrap_or_default();
            let share = left / (self.paths.len() - result.len());
            let sample = extract(root, index, path, &anchors, share)?;
            left -= sample.bytes();
            result.push((ordinal, sample));
        }
        result.sort_unstable_by_key(|(ordinal, _)| *ordinal);
        Ok(result.into_iter().map(|(_, sample)| sample).collect())
    }
}

/// Share a byte allowance across permitted files. Spend unused space from
/// short declarations on longer excerpts. One stale line cannot hide the
/// remaining evidence in that file.
pub fn task_excerpts<'a>(
    root: Option<&Path>,
    index: &Inventory,
    anchors: BTreeMap<&'a str, BTreeSet<usize>>,
    mut budget: usize,
) -> (Vec<Extract>, Vec<&'a str>) {
    let mut omitted = vec![];
    let Some(root) = root else {
        return (vec![], anchors.into_keys().collect());
    };
    let mut readable = vec![];
    for (path, lines) in anchors {
        let Some(file) = index.files.iter().find(|file| file.path == path) else {
            omitted.push(path);
            continue;
        };
        let points: Vec<_> = lines
            .iter()
            .copied()
            .filter(|i| (1..=file.lines).contains(i))
            .collect();
        if points.is_empty() {
            omitted.push(path);
        } else {
            readable.push((file.bytes, path, points.len() < lines.len(), points));
        }
    }
    readable.sort_by_key(|(size, path, ..)| (*size, *path));
    let count = readable.len();
    let mut sources = vec![];
    for (n, (_, path, stale, points)) in readable.into_iter().enumerate() {
        match extract(root, index, path, &points, budget / (count - n)) {
            Ok(mut part) if !part.lines.is_empty() => {
                budget -= part.bytes();
                part.partial |= stale;
                sources.push(part);
            }
            _ => omitted.push(path),
        }
    }
    (sources, omitted)
}

/// Use actual public symbols as anchors. For code without known entry points,
/// sample several positions so later definitions can also be discovered.
pub fn extract(
    root: &Path,
    index: &Inventory,
    path: &str,
    anchors: &[usize],
    limit: usize,
) -> Result<Extract> {
    sample(root, index, path, anchors, limit, false)
}

pub(crate) fn sample(
    root: &Path,
    index: &Inventory,
    path: &str,
    anchors: &[usize],
    limit: usize,
    forward: bool,
) -> Result<Extract> {
    let file = index
        .files
        .iter()
        .find(|f| f.path == path)
        .ok_or_else(|| anyhow::anyhow!("file outside snapshot"))?;
    let mut out = Extract {
        path: path.to_owned(),
        lines: BTreeMap::new(),
        partial: false,
        continuations: BTreeMap::new(),
    };
    if file.lines == 0 {
        return Ok(out);
    }
    ensure!(
        anchors.iter().all(|&n| (1..=file.lines).contains(&n)),
        "invalid source anchor"
    );
    let raw = excerpt(root, index, path, 1, file.lines - 1)?;
    let lines: Vec<_> = raw.lines().collect();
    let mut points: BTreeSet<usize> = anchors.iter().copied().collect();
    if anchors.is_empty() {
        points.extend((1..=lines.len()).step_by((lines.len() / 6).max(1)));
    }
    // Distance to the nearest anchor determines inclusion. Output remains in
    // original line order. Never cut a source line or a multibyte character.
    let mut order: Vec<_> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, text)| {
            if text.trim().is_empty() {
                return None;
            }
            let n = i + 1;
            let before = points
                .range(..=n)
                .next_back()
                .map(|p| n - p)
                .unwrap_or(usize::MAX);
            // A requested definition starts at its declaration or its first
            // missing line. Share space across the requested bodies first.
            if forward {
                return Some((before, n));
            }
            let after = points
                .range(n..)
                .next()
                .map(|p| p - n)
                .unwrap_or(usize::MAX);
            // Include the header after explicit anchors. A tight allowance
            // must not spend the last bytes on imports instead of the call.
            Some((before.min(after).min(n), n))
        })
        .collect();
    order.sort_unstable();
    let mut left = limit;
    for (_, n) in order {
        let line = lines[n - 1].trim_end();
        let size = line.len() + LINE_OVERHEAD;
        if size <= left {
            out.lines.insert(n, line.into());
            left -= size;
        } else {
            out.partial = true;
        }
    }
    if out.partial && index.blind && !forward {
        out.locate_continuations(index, &lines);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Answer, Operation};
    use airstrike_discovery::{Options, SourceFile, Surface, scan};
    use std::fs;

    #[test]
    fn area_answers_must_bridge_the_assigned_task_to_a_new_allowed_file() {
        let root = tempfile::tempdir().unwrap();
        for name in ["edit", "limits", "parse", "other", "hidden", "test_edit"] {
            fs::write(root.path().join(format!("{name}.py")), "pass\npass\n").unwrap();
        }
        let index = scan(
            root.path(),
            &Options {
                blind: false,
                exclude: vec!["hidden.py".into()],
                ..Default::default()
            },
        )
        .unwrap();
        let answer = |subject: &str, question: &str, refs: &[&str]| Answer {
            subject: subject.into(),
            question_id: question.into(),
            evidence: refs.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let assessment = Assessment {
            operations: vec![Operation {
                id: "edit".into(),
                area: "documents".into(),
                evidence: vec!["edit.py:1".into()],
                questions: vec!["Q3".into()],
                ..Default::default()
            }],
            answers: vec![
                answer("documents", "Q3", &["other.py:1"]),
                answer("documents", "Q4", &["edit.py:2", "other.py:1"]),
                answer("documents", "Q3", &["edit.py:999", "other.py:1"]),
                answer(
                    "documents",
                    "Q3",
                    &[
                        "edit.py:2",
                        "limits.py:1",
                        "hidden.py:1",
                        "test_edit.py:1",
                        "parse.py:1",
                    ],
                ),
                answer("edit", "Q3", &["edit.py:2", "limits.py:2"]),
            ],
            ..Default::default()
        };
        let mut anchors = BTreeMap::from([("edit.py", BTreeSet::from([1]))]);
        add_task_sources(&index, &assessment, ["edit"].into_iter(), &mut anchors);
        assert_eq!(
            anchors,
            BTreeMap::from([
                ("edit.py", BTreeSet::from([1])),
                ("limits.py", BTreeSet::from([2])),
                ("parse.py", BTreeSet::from([1])),
            ])
        );
    }

    #[test]
    fn answer_citations_cannot_displace_the_original_anchors_or_flood_a_batch() {
        let root = tempfile::tempdir().unwrap();
        for n in 0..6 {
            fs::write(root.path().join(format!("file{n}.py")), "pass\n".repeat(30)).unwrap();
        }
        let index = scan(root.path(), &Options::default()).unwrap();
        let mut assessment = Assessment::default();
        for n in 0..25 {
            let id = format!("task{n}");
            assessment.operations.push(Operation {
                id: id.clone(),
                questions: vec!["Q3".into()],
                ..Default::default()
            });
            assessment.answers.push(Answer {
                subject: id,
                question_id: "Q3".into(),
                evidence: vec![format!("file{}.py:{}", n % 6, n + 1)],
                ..Default::default()
            });
        }
        let mut anchors = BTreeMap::from([("file5.py", BTreeSet::from([30]))]);
        add_task_sources(
            &index,
            &assessment,
            assessment.operations.iter().map(|op| op.id.as_str()),
            &mut anchors,
        );
        assert!(anchors["file5.py"].contains(&30));
        assert_eq!(anchors.len(), 5);
        assert_eq!(anchors.values().map(BTreeSet::len).sum::<usize>(), 13);
    }

    #[test]
    fn budget_priority_does_not_lose_operations_or_starve_a_second_component() {
        let tmp = tempfile::tempdir().unwrap();
        let main = "src/alpha/lib.rs";
        let public = "ui/frames/open.ts";
        for path in [main, public, "bin/side.sh"] {
            let file = tmp.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "return_value").unwrap();
        }
        let mut index = scan(tmp.path(), &Options::default()).unwrap();
        index.surfaces = (0..151)
            .map(|n| Surface {
                path: if n == 150 { public } else { main }.into(),
                kind: "command".into(),
                line: 1,
                id: format!("s{n}"),
                ..Default::default()
            })
            .collect();
        for file in &mut index.files {
            file.bytes = SOURCE_BYTES;
        }
        let work = product_batches(&index, 10);
        assert_eq!(work.len(), 5);
        assert_eq!(work[0].paths, [main]);
        assert!(work[1].paths.contains(&public.into()));
        let mut ids: Vec<_> = work
            .iter()
            .flat_map(|b| b.entries.iter().copied())
            .collect();
        ids.sort();
        assert_eq!(ids, (0..151).collect::<Vec<_>>());
        assert!(work.iter().all(|b| b.entries.len() <= MAX_ENTRIES));
    }

    #[test]
    fn many_manual_sections_cannot_displace_public_operations() {
        let mut index = Inventory::default();
        let file = |path: String, kind: &str| SourceFile {
            path,
            kind: kind.into(),
            language: String::new(),
            bytes: 1,
            lines: 1,
            digest: String::new(),
        };
        for i in 0..72 {
            let path = format!("app/src/command{i}.rs");
            index.surfaces.push(Surface {
                path: path.clone(),
                kind: "command".into(),
                ..Default::default()
            });
            index.files.push(file(path, "source"));
        }
        for section in 0..24 {
            for page in 0..18 {
                index
                    .files
                    .push(file(format!("manual/{section}/{page}.md"), "documentation"));
            }
        }
        let work = batches(&index);
        assert_eq!(
            work.iter()
                .take(4)
                .map(|batch| batch.entries.len())
                .sum::<usize>(),
            72
        );
        assert_eq!(
            work.iter().map(|batch| batch.paths.len()).sum::<usize>(),
            index.files.len()
        );
    }

    #[test]
    fn short_files_release_their_allowance_even_when_the_large_file_comes_first() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("app.py"), "value = 1\n".repeat(3000)).unwrap();
        for n in 1..MAX_FILES {
            fs::write(root.path().join(format!("small{n}.py")), "pass\n").unwrap();
        }
        let index = scan(root.path(), &Options::default()).unwrap();
        let work = batches(&index);
        assert_eq!(work.len(), 1);
        let files = work[0].extract(root.path(), &index).unwrap();
        assert_eq!(files[0].path, "app.py");
        assert_eq!(files[0].lines.len(), 3000);
        assert!(files.iter().all(|f| !f.partial));
        assert!(files.iter().map(|f| &f.path).eq(&work[0].paths));
    }

    #[test]
    fn surplus_turns_cover_numbered_source_lines_and_keep_tests_hidden() {
        let root = tempfile::tempdir().unwrap();
        let text = "value = 1\n".repeat(3000) + "def test_hidden():\n  assert False\n";
        for name in ["a.py", "b.py", "test_hidden.py"] {
            fs::write(root.path().join(name), &text).unwrap();
        }
        let index = scan(root.path(), &Options::default()).unwrap();
        assert!(index.files.iter().map(|f| f.bytes).sum::<usize>() < SOURCE_BYTES);
        let tight = product_batches(&index, 1);
        assert_eq!(tight.len(), 1);
        let files = tight[0].extract(root.path(), &index).unwrap();
        assert!(files.iter().all(|f| f.partial));
        assert!(files.iter().map(Extract::bytes).sum::<usize>() <= SOURCE_BYTES);

        let roomy = product_batches(&index, 2);
        assert_eq!(roomy.len(), 2);
        for (batch, name) in roomy.iter().zip(["a.py", "b.py"]) {
            assert_eq!(batch.paths, [name]);
            let files = batch.extract(root.path(), &index).unwrap();
            assert_eq!(files[0].lines.len(), 3000);
            assert!(!files[0].partial);
        }
    }

    #[test]
    fn splits_preserve_public_assignments_and_reserve_definition_reads() {
        let root = tempfile::tempdir().unwrap();
        for n in 0..=MAX_FILES {
            fs::write(
                root.path().join(format!("file{n:02}.py")),
                format!("@cli.command()\ndef run{n}(): pass\n"),
            )
            .unwrap();
        }
        let mut index = scan(root.path(), &Options::default()).unwrap();
        for file in index.files.iter_mut().take(3) {
            file.bytes = 50_000;
        }
        let original = batches(&index);
        assert_eq!(original.len(), 2);
        for turns in 0..=4 {
            assert_eq!(product_batches(&index, turns), original);
        }
        let split = product_batches(&index, 6);
        assert_eq!(split.len(), 3);
        assert_eq!(split[0].paths, ["file00.py"]);
        assert_eq!(split[2], original[1]);
        assert!(
            split
                .iter()
                .flat_map(|b| &b.entries)
                .copied()
                .eq(0..=MAX_FILES)
        );
        for batch in split {
            assert!(
                batch
                    .entries
                    .iter()
                    .map(|&i| &index.surfaces[i].path)
                    .eq(&batch.paths)
            );
        }
    }

    #[test]
    fn stale_lines_and_missing_files_do_not_displace_a_valid_declaration() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("lib.rs"), "mod files;").unwrap();
        let line = "pub fn save_document(doc: &mut Document) -> Result<(), Error> {";
        std::fs::write(root.join("files.rs"), line).unwrap();
        let index = airstrike_discovery::scan(root, &Default::default()).unwrap();
        let anchors = BTreeMap::from([
            ("lib.rs", BTreeSet::from([1])),
            ("files.rs", BTreeSet::from([0, 1, 500])),
            ("outside.rs", BTreeSet::from([1])),
        ]);
        let budget = "mod files;".len() + 12 + line.len() + 12;
        let (sources, omitted) = task_excerpts(Some(root), &index, anchors, budget);
        assert_eq!(omitted, ["outside.rs"]);
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[1].lines[&1], line);
        assert!(sources[1].partial);
    }

    #[test]
    fn later_anchors_retain_real_line_numbers_and_blind_reads_stay_blind() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("app.py");
        let mut text = "a = 1\n".repeat(100);
        text.push_str("send_message()\ndef test_hidden():\n  assert 'held out'\n");
        fs::write(&path, text).unwrap();
        let index = scan(root.path(), &Options::default()).unwrap();
        let sample = extract(root.path(), &index, "app.py", &[101], 26).unwrap();
        assert!(sample.partial);
        assert_eq!(sample.lines.len(), 1);
        assert_eq!(sample.lines.get(&101).unwrap(), "send_message()");
        let full = extract(root.path(), &index, "app.py", &[], SOURCE_BYTES).unwrap();
        assert!(!full.lines.contains_key(&102));
        assert!(!full.lines.contains_key(&103));
        fs::write(&path, "different()").unwrap();
        assert!(extract(root.path(), &index, "app.py", &[], 100).is_err());
    }
}
