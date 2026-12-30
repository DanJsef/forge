use super::repository_browser::{self, BrowseError, Tag};
use super::repository_browser_tests::{checkout_state, two_worktree_fixture};
use super::tag_operations;
use super::test_git::git;

fn tags(f: &super::repository_browser_tests::Fixture) -> Vec<Tag> {
    repository_browser::browse(&f.store, "GT").unwrap().tags
}

#[test]
fn lightweight_and_annotated_tags_are_created_at_the_chosen_commit_and_read_back() {
    let f = two_worktree_fixture();
    let before = (checkout_state(&f.repo), checkout_state(&f.buoy));
    let light = tag_operations::create_tag(&f.store, "GT", "v1", &f.commits["shared"], None).unwrap();
    assert_eq!(
        light,
        Tag {
            name: "v1".into(),
            commit: f.commits["shared"].clone(),
            annotated: false
        }
    );
    let note = tag_operations::create_tag(&f.store, "GT", "v2", &f.commits["buoy"], Some("Second release")).unwrap();
    assert!(note.annotated);
    assert_eq!(git(&f.repo, &["cat-file", "-t", "refs/tags/v2"]).trim(), "tag");
    assert_eq!(
        git(&f.repo, &["tag", "-l", "--format=%(contents:subject)", "v2"]).trim(),
        "Second release"
    );
    assert_eq!(
        tags(&f),
        vec![
            light,
            Tag {
                name: "v2".into(),
                commit: f.commits["buoy"].clone(),
                annotated: true
            }
        ]
    );
    assert_eq!((checkout_state(&f.repo), checkout_state(&f.buoy)), before);
}

#[test]
fn a_blank_message_makes_a_lightweight_tag_and_bad_or_taken_names_change_nothing() {
    let f = two_worktree_fixture();
    let blank = tag_operations::create_tag(&f.store, "GT", "v1", &f.commits["main"], Some("  ")).unwrap();
    assert!(!blank.annotated);
    for name in ["v1", "-x", "bad..name", ""] {
        let error = tag_operations::create_tag(&f.store, "GT", name, &f.commits["root"], None).unwrap_err();
        assert!(matches!(error, BrowseError::Refused(_)), "{name}: {error:?}");
    }
    assert_eq!(tags(&f).len(), 1);
    assert_eq!(tags(&f)[0].commit, f.commits["main"]);
}

#[test]
fn a_tag_without_a_message_is_plain_and_unsigned_when_the_operator_signs_tags() {
    let f = two_worktree_fixture();
    git(&f.repo, &["config", "tag.gpgSign", "true"]);
    let tag = tag_operations::create_tag(&f.store, "GT", "v1", &f.commits["shared"], None).unwrap();
    assert!(!tag.annotated);
    assert_eq!(git(&f.repo, &["cat-file", "-t", "refs/tags/v1"]).trim(), "commit");
}

#[test]
fn delete_removes_only_the_local_tag() {
    let f = two_worktree_fixture();
    tag_operations::create_tag(&f.store, "GT", "v1", &f.commits["shared"], Some("Ship")).unwrap();
    tag_operations::create_tag(&f.store, "GT", "keep", &f.commits["shared"], None).unwrap();
    git(&f.repo, &["push", "-q", "origin", "refs/tags/v1"]);
    let deleted = tag_operations::delete_tag(&f.store, "GT", "v1").unwrap();
    assert_eq!(deleted.name, "v1");
    assert_eq!(
        tags(&f).iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        vec!["keep"]
    );
    assert!(git(&f.repo, &["ls-remote", "--tags", "origin"]).contains("refs/tags/v1"));
    let error = tag_operations::delete_tag(&f.store, "GT", "v1").unwrap_err();
    assert!(matches!(error, BrowseError::Refused(_)), "{error:?}");
}

#[test]
fn checking_out_a_tag_detaches_the_worktree_at_its_commit() {
    let f = two_worktree_fixture();
    tag_operations::create_tag(&f.store, "GT", "v1", &f.commits["shared"], Some("Ship")).unwrap();
    let tag = tags(&f).remove(0);
    let request = super::operator_branches::DetachHead {
        worktree: f.repo.to_string_lossy().into_owned(),
        commit: tag.commit.clone(),
    };
    super::operator_branches::detach_head(&f.store, "GT", request).unwrap();
    assert!(!super::test_git::git_status(&f.repo, &["symbolic-ref", "-q", "HEAD"]).0);
    assert_eq!(git(&f.repo, &["rev-parse", "HEAD"]).trim(), f.commits["shared"]);
}
