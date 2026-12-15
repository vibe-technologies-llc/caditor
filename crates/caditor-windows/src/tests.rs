use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

use tempfile::TempDir;

use crate::{
    ButtonRect, CREDENTIAL_BLOB_LIMIT, FileId, HIDDEN_ATTRIBUTE, battery_flag, boot_id,
    client_area_animations, cluster_size, delete_credential, duplicate_extents,
    files::{verbatim_for_tests, without_verbatim_for_tests},
    final_path, high_contrast, machine_guid,
    maximize::client_point,
    move_file_durably, process_running, read_credential, replace_file, write_credential,
};

#[test]
fn a_replaced_file_takes_the_new_contents_and_keeps_its_attributes() {
    let dir = TempDir::new().unwrap();
    let target = dir.path().join("model.caditor");
    let replacement = dir.path().join("model.tmp");

    OpenOptions::new()
        .write(true)
        .create_new(true)
        .attributes(HIDDEN_ATTRIBUTE)
        .open(&target)
        .unwrap()
        .write_all(b"old")
        .unwrap();
    fs::write(&replacement, "new").unwrap();

    let backup = dir.path().join("model.backup");

    replace_file(&replacement, &target, &backup).unwrap();

    let attributes = fs::metadata(&target).unwrap().file_attributes();

    assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    assert_eq!(fs::read_to_string(&backup).unwrap(), "old");
    assert_ne!(attributes & HIDDEN_ATTRIBUTE, 0);
    assert!(!replacement.exists());
}

#[test]
fn replacing_a_missing_file_fails_and_leaves_the_replacement() {
    let dir = TempDir::new().unwrap();
    let target = dir.path().join("missing.caditor");
    let replacement = dir.path().join("model.tmp");

    fs::write(&replacement, "new").unwrap();

    let backup = dir.path().join("missing.backup");

    assert!(replace_file(&replacement, &target, &backup).is_err());
    assert!(replacement.exists());
    assert!(!target.exists());
    assert!(!backup.exists());
}

#[test]
fn a_durable_move_replaces_what_is_there() {
    let dir = TempDir::new().unwrap();
    let from = dir.path().join("from");
    let to = dir.path().join("to");

    fs::write(&from, "moved").unwrap();
    fs::write(&to, "old").unwrap();

    move_file_durably(&from, &to).unwrap();

    assert_eq!(fs::read_to_string(&to).unwrap(), "moved");
    assert!(!from.exists());
}

#[test]
fn a_file_keeps_its_identity_through_a_rename_and_differs_from_others() {
    let dir = TempDir::new().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");

    fs::write(&first, "a").unwrap();
    fs::write(&second, "b").unwrap();

    let open = fs::File::open(&first).unwrap();
    let renamed = dir.path().join("renamed");

    let before = FileId::of(&open).unwrap();

    fs::rename(&first, &renamed).unwrap();

    assert_eq!(FileId::of_path(&renamed).unwrap(), before);
    assert_ne!(FileId::of_path(&second).unwrap(), before);
    assert!(FileId::of_path(&first).is_err());
}

#[test]
fn this_process_is_running_and_the_idle_process_is_not_ours_to_see() {
    assert!(process_running(std::process::id()));
    assert!(!process_running(0));
}

#[test]
fn the_machine_has_an_identifier_that_stays_the_same() {
    let guid = machine_guid();

    assert!(
        guid.as_ref()
            .is_none_or(|guid| guid.chars().filter(char::is_ascii_hexdigit).count() >= 16)
    );
    assert_eq!(machine_guid(), guid);
    assert_eq!(boot_id(), boot_id());
}

#[test]
fn paths_are_made_verbatim_for_long_names() {
    assert_eq!(
        verbatim_for_tests(Path::new(r"C:\models\a.caditor")).unwrap(),
        r"\\?\C:\models\a.caditor"
    );
    assert_eq!(
        verbatim_for_tests(Path::new(r"\\server\share\a.caditor")).unwrap(),
        r"\\?\UNC\server\share\a.caditor"
    );
    assert_eq!(
        verbatim_for_tests(Path::new(r"\\?\C:\a.caditor")).unwrap(),
        r"\\?\C:\a.caditor"
    );
}

#[test]
fn verbatim_prefixes_are_dropped_from_final_paths() {
    assert_eq!(
        without_verbatim_for_tests(r"\\?\C:\models\a.caditor"),
        r"C:\models\a.caditor"
    );
    assert_eq!(
        without_verbatim_for_tests(r"\\?\UNC\server\share\a.caditor"),
        r"\\server\share\a.caditor"
    );
    assert_eq!(
        without_verbatim_for_tests(r"\\?\Volume{1}\a.caditor"),
        r"\\?\Volume{1}\a.caditor"
    );
}

#[test]
fn the_final_path_of_a_file_is_absolute_without_a_verbatim_prefix_and_in_its_real_case() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("Model.caditor");

    fs::write(&file, "a").unwrap();

    let shouted = dir.path().join("MODEL.CADITOR");

    let resolved = final_path(&shouted).unwrap();

    assert!(resolved.is_absolute());
    assert!(!resolved.to_string_lossy().starts_with(r"\\?\"));
    assert!(resolved.ends_with("Model.caditor"));
    assert!(final_path(&dir.path().join("missing")).is_err());
}

#[test]
fn a_volume_without_block_cloning_reports_an_error_and_one_with_it_a_cluster_size() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("a");

    fs::write(&file, vec![1u8; 3 * 65536]).unwrap();

    let open = fs::File::open(&file).unwrap();

    match cluster_size(&open) {
        Ok(size) => assert!(size.is_power_of_two() && size >= 4096),

        Err(_) => {
            let target = tempfile::tempfile().unwrap();

            assert!(duplicate_extents(&open, &target, 0, 0, 65536).is_err());
        }
    }
}

#[test]
fn a_button_holds_its_top_left_edges_and_not_its_bottom_right_ones() {
    let button = ButtonRect::new(100, 4, 140, 36);

    assert!(button.contains(100, 4));
    assert!(button.contains(139, 35));
    assert!(!button.contains(140, 20));
    assert!(!button.contains(120, 36));
    assert!(!button.contains(99, 20));
    assert!(!button.contains(120, 3));
}

#[test]
fn a_hit_test_position_keeps_the_sign_of_each_half() {
    let lparam = ((-20_i16 as u16 as isize) << 16) | (-1280_i16 as u16 as isize);

    let point = client_point(lparam);

    assert_eq!((point.x, point.y), (-1280, -20));
}

#[test]
fn the_battery_flag_is_read() {
    assert!(battery_flag().is_ok());
}

#[test]
fn the_client_area_animation_setting_is_read() {
    assert!(client_area_animations().is_ok());
}

#[test]
fn the_high_contrast_setting_is_read() {
    assert!(high_contrast().is_ok());
}

#[test]
fn a_credential_is_written_read_replaced_and_deleted() {
    let target = format!("caditor test credential {}", std::process::id());

    assert_eq!(read_credential(&target).unwrap(), None);

    write_credential(&target, "caditor", b"first").unwrap();
    write_credential(&target, "caditor", b"second").unwrap();

    assert_eq!(read_credential(&target).unwrap(), Some(b"second".to_vec()));

    assert!(delete_credential(&target).unwrap());
    assert!(!delete_credential(&target).unwrap());
    assert_eq!(read_credential(&target).unwrap(), None);
}

#[test]
fn a_credential_larger_than_the_limit_is_refused() {
    let target = format!("caditor test oversized credential {}", std::process::id());
    let blob = vec![0u8; CREDENTIAL_BLOB_LIMIT + 1];

    let error = write_credential(&target, "caditor", &blob).unwrap_err();

    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
}
