//! # bms-package-manager
//!
//! Package lifecycle, installation, registry management, and discovery layer for `.bmsp` packages.

pub mod add;
pub mod archive;
pub mod base_match;
pub mod chart_base;
pub mod collection;
pub mod error;
pub mod export;
pub mod fetch;
pub mod file_dialog;
pub mod flac;
pub mod grouping;
pub mod ir;
pub mod key_sets;
pub mod library;
pub mod manager;
pub mod net;
pub mod pack;
pub mod registry;
pub mod same_song;
pub mod serve;
pub mod song_tree;
pub mod songs;
pub mod storage;
pub mod table;
pub mod table_fetch;
pub mod table_ops;
pub mod updater;
pub mod vfs;

pub use add::{
    add_path, is_archive, AddError, AddOptions, AddProgress, AddReport, AddSource, Added,
    FolderMode, InstalledSong, SkipReason, Skipped,
};
pub use archive::{
    extract_archive, extract_archive_with_cancel, extract_zip_archive, find_seven_zip,
    is_archive_path, PackSong, PackSource,
};
pub use error::PackageManagerError;
pub use export::{export_package_to_folder, export_package_to_folder_with_progress, ExportStats};
pub use flac::encode_wav_to_flac;
pub use library::{
    absolute_dir, as_drive_letter, is_source_entry, library_entry, library_file, load_library,
    optical_drives, save_library,
};
pub use manager::{InstalledPackage, PackageManager};
pub use net::{
    find_available_updates, upgrade_packages, DownloadProgressCallback, DownloadTempFile,
    HttpClient, NoopProgressCallback, PackageUpdateInfo, RegistryCacheManager,
    RemotePackageInstaller, DEFAULT_CONNECT_TIMEOUT, DEFAULT_READ_TIMEOUT, GLOBAL_MAX_PACKAGE_SIZE,
};
pub use pack::{
    analyze_bms_folder, analyze_song, find_bms_song_roots, pack_bms_folder,
    pack_bms_folder_advanced_with_progress, pack_bms_folder_profile,
    pack_bms_folder_profile_with_progress, pack_song_with_progress, AudioPackMode, BgaPackMode,
    PackOptions, PackOutput, PackProfile,
};
pub use registry::{
    remote::{CompanionBgaMetadata, RemotePackageMetadata, RemoteRegistryIndex},
    sources::{RegistrySource, SourcesConfig},
    BgaStatus, PackageRecord, PackageStateRecord, Registry,
};
pub use serve::{build_serve_state, compute_file_sha256, get_local_ip, BmsServeServer, ServeState};
pub use storage::PackageStorage;
pub use table::{fetch_table, resolve_url, TableError, TableStore, UpdateOutcome};
pub use updater::PackageUpdater;
pub use vfs::{VfsEntry, VirtualBmsFs, VirtualFile, WebDavServer};

#[cfg(test)]
mod tests {
    use super::*;
    use bms_package::{Manifest, Package, PackageBuilder};

    fn create_test_package_bytes(id: &str, name: &str, extra_byte: u8) -> Vec<u8> {
        let manifest = Manifest::new(id, name).with_author("Test Author");
        let mut builder = PackageBuilder::new(manifest);
        builder
            .add_file("bms/test.bms", b"#TITLE Sample\n#BPM 150".to_vec())
            .unwrap();
        builder
            .add_file("audio/01.wav", vec![1, 2, 3, 4, extra_byte])
            .unwrap();
        builder.build_to_bytes().unwrap()
    }

    #[test]
    fn test_package_lifecycle_install_states_and_uninstall() {
        let temp_dir = std::env::temp_dir().join(format!(
            "bpm_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let mut manager = PackageManager::new(&temp_dir).unwrap();

        // 1. Install state 1
        let pkg_v1 = create_test_package_bytes("com.example.song", "Song V1", 5);
        let hash_v1 = Package::from_bytes(pkg_v1.clone()).unwrap().state_hash();
        let installed1 = manager.install_from_bytes(pkg_v1.clone()).unwrap();
        assert_eq!(installed1.id, "com.example.song");
        assert_eq!(installed1.state_hash, hash_v1);
        assert_eq!(installed1.name, "Song V1");

        // Duplicate install rejected
        let dup_res = manager.install_from_bytes(pkg_v1);
        assert!(matches!(
            dup_res,
            Err(PackageManagerError::AlreadyInstalled { .. })
        ));

        // 2. Install state 2 (Multi-state support)
        let pkg_v2 = create_test_package_bytes("com.example.song", "Song V2", 6);
        let hash_v2 = Package::from_bytes(pkg_v2.clone()).unwrap().state_hash();
        let installed2 = manager.install_from_bytes(pkg_v2).unwrap();
        assert_eq!(installed2.state_hash, hash_v2);

        // Verify active state is hash_v2
        let active = manager.get_active_package("com.example.song").unwrap();
        assert_eq!(active.state_hash, hash_v2);

        // Switch active state back to hash_v1
        manager.set_active("com.example.song", &hash_v1).unwrap();
        let active_switched = manager.get_active_package("com.example.song").unwrap();
        assert_eq!(active_switched.state_hash, hash_v1);

        // Test opening installed package and reading entry
        let opened_pkg = active_switched.open().unwrap();
        assert!(opened_pkg.contains("bms/test.bms"));
        assert!(opened_pkg.contains("audio/01.wav"));

        // 3. Uninstall state 1
        manager.uninstall("com.example.song", &hash_v1).unwrap();
        assert_eq!(
            manager.get_installed_states("com.example.song"),
            vec![hash_v2.clone()]
        );

        // 4. Uninstall last state
        manager.uninstall("com.example.song", &hash_v2).unwrap();
        assert!(manager.get_active_package("com.example.song").is_none());
        assert!(manager.list_active_packages().is_empty());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_corrupted_package_install_leaves_registry_clean() {
        let temp_dir = std::env::temp_dir().join(format!(
            "bpm_test_corrupt_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let mut manager = PackageManager::new(&temp_dir).unwrap();

        // Attempt to install garbage bytes
        let invalid_bytes = vec![0xDE, 0xAD, 0xBE, 0xEF];
        let result = manager.install_from_bytes(invalid_bytes);
        assert!(result.is_err());

        // Registry and active packages must remain completely clean
        assert!(manager.list_active_packages().is_empty());
        assert!(manager.registry().packages.is_empty());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_nonexistent_uninstall_and_activate_errors() {
        let temp_dir = std::env::temp_dir().join(format!(
            "bpm_test_err_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let mut manager = PackageManager::new(&temp_dir).unwrap();

        // Uninstall nonexistent package
        assert!(matches!(
            manager.uninstall("nonexistent.id", "deadbeef"),
            Err(PackageManagerError::PackageNotFound(_))
        ));

        // Activate nonexistent package
        assert!(matches!(
            manager.set_active("nonexistent.id", "deadbeef"),
            Err(PackageManagerError::PackageNotFound(_))
        ));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_import_existing_bms_folder() {
        let temp_dir = std::env::temp_dir().join(format!(
            "bpm_test_import_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        // Create a simulated BMS song folder
        let song_folder = temp_dir.join("sakura_storm");
        std::fs::create_dir_all(&song_folder).unwrap();

        let bms_content =
            b"#TITLE Sakura Storm\n#ARTIST Ryu*\n#GENRE Happy Hardcore\n#00111:01000000";
        std::fs::write(song_folder.join("main.bms"), bms_content).unwrap();
        std::fs::write(song_folder.join("01.wav"), vec![0x12, 0x34]).unwrap();

        let storage_dir = temp_dir.join("bpm_storage");
        let mut manager = PackageManager::new(&storage_dir).unwrap();

        // Import the folder
        let installed = manager.import_folder(&song_folder, None).unwrap();
        assert_eq!(installed.id, "ryu.sakura_storm");
        assert_eq!(installed.name, "Sakura Storm");
        assert_eq!(installed.author, Some("Ryu*".to_string()));

        // Check active package
        let active = manager.get_active_package("ryu.sakura_storm").unwrap();
        let pkg = active.open().unwrap();
        assert!(pkg.contains("main.bms"));
        assert!(pkg.contains("01.wav"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_atomic_delta_update_and_rollback() {
        let temp_dir = std::env::temp_dir().join(format!(
            "bpm_test_delta_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let mut manager = PackageManager::new(&temp_dir).unwrap();

        // 1. Install Base Package
        let pkg_v1 = create_test_package_bytes("com.example.delta_song", "Delta Song V1", 5);
        let hash_v1 = Package::from_bytes(pkg_v1.clone()).unwrap().state_hash();
        manager.install_from_bytes(pkg_v1.clone()).unwrap();

        let active_v1 = manager
            .get_active_package("com.example.delta_song")
            .unwrap();
        assert_eq!(active_v1.state_hash, hash_v1);

        // 2. Create Target Package and generate Delta (.bmdp)
        let manifest_v2 = Manifest::new("com.example.delta_song", "Delta Song V2");
        let mut builder_v2 = PackageBuilder::new(manifest_v2);
        builder_v2
            .add_file("bms/test.bms", b"#TITLE Sample\n#BPM 150".to_vec())
            .unwrap();
        builder_v2
            .add_file("audio/01.wav", vec![9, 9, 9]) // modified
            .unwrap();
        builder_v2
            .add_file("bms/insane.bms", b"#TITLE Insane\n#PLAYLEVEL 12".to_vec()) // added
            .unwrap();
        let pkg_v2 = builder_v2.build_to_bytes().unwrap();
        let hash_v2 = Package::from_bytes(pkg_v2.clone()).unwrap().state_hash();

        let delta_bytes = PackageUpdater::create_delta_between_packages(&pkg_v1, &pkg_v2).unwrap();

        // 3. Apply Delta onto PackageManager
        let installed_v2 = manager.apply_delta_bytes(&delta_bytes).unwrap();
        assert_eq!(installed_v2.state_hash, hash_v2);

        let active_v2 = manager
            .get_active_package("com.example.delta_song")
            .unwrap();
        assert_eq!(active_v2.state_hash, hash_v2);

        let opened_v2 = active_v2.open().unwrap();
        assert!(opened_v2.contains("bms/insane.bms"));
        assert_eq!(opened_v2.read_entry("audio/01.wav").unwrap(), vec![9, 9, 9]);

        // 4. Base state remains intact in state history
        let states = manager.get_installed_states("com.example.delta_song");
        assert!(states.contains(&hash_v1));
        assert!(states.contains(&hash_v2));

        // 5. Try applying delta onto non-existent base package
        let orphan_v1 = create_test_package_bytes("com.other.orphan", "Orphan", 1);
        let orphan_v2 = create_test_package_bytes("com.other.orphan", "Orphan V2", 2);
        let orphan_delta =
            PackageUpdater::create_delta_between_packages(&orphan_v1, &orphan_v2).unwrap();

        let orphan_res = manager.apply_delta_bytes(&orphan_delta);
        assert!(matches!(
            orphan_res,
            Err(PackageManagerError::BaseStateNotInstalled { .. })
        ));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_bga_companion_install_and_remove_lifecycle() {
        let temp_dir = std::env::temp_dir().join(format!(
            "bpm_test_bga_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        let mut manager = PackageManager::new(&temp_dir).unwrap();

        // 1. Install base package without video
        let manifest = Manifest::new("com.example.bgasong", "BGA Song");
        let mut builder = PackageBuilder::new(manifest);
        builder
            .add_file("song.bms", b"#TITLE BGA Song\n#00111:01".to_vec())
            .unwrap();
        builder.add_file("01.wav", vec![1, 2, 3]).unwrap();
        let base_bytes = builder.build_to_bytes().unwrap();

        let installed = manager.install_from_bytes(base_bytes).unwrap();
        assert_eq!(installed.bga_status, BgaStatus::None);

        // 2. Create BGA companion package
        let bga_manifest = Manifest::new_bga_companion(
            "com.example.bgasong.bga",
            "BGA Song Companion",
            "com.example.bgasong",
        );
        let mut bga_builder = PackageBuilder::new(bga_manifest);
        bga_builder
            .add_file("video.mp4", vec![0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02])
            .unwrap();
        let bga_bytes = bga_builder.build_to_bytes().unwrap();

        // 3. Install BGA companion
        let target_id = manager.install_bga_companion_from_bytes(bga_bytes).unwrap();
        assert_eq!(target_id, "com.example.bgasong");

        // Verify status is Companion
        let pkg = manager.get_active_package("com.example.bgasong").unwrap();
        assert_eq!(pkg.bga_status, BgaStatus::Companion);

        // Verify storage archives exist (Pure BMSP Archive Storage)
        let state_dir = manager
            .storage()
            .state_dir("com.example.bgasong", &installed.state_hash);
        assert!(state_dir.join("package.bmsp").exists());
        assert!(state_dir.join("manifest.json").exists());
        let companion_path = state_dir.join("com.example.bgasong.bga.bmsp");
        assert!(companion_path.exists());

        // Verify companion archive contains video
        let bga_archive = bms_package::Package::open(&companion_path).unwrap();
        assert!(bga_archive.contains("video.mp4"));

        // 4. Remove BGA companion (diet)
        let reclaimed = manager.remove_bga_companion("com.example.bgasong").unwrap();
        assert!(reclaimed > 0);

        // Verify status is None and companion archive removed
        let pkg_after = manager.get_active_package("com.example.bgasong").unwrap();
        assert_eq!(pkg_after.bga_status, BgaStatus::None);
        assert!(!companion_path.exists());
        // Base package archive still intact
        assert!(state_dir.join("package.bmsp").exists());
        let base_opened = pkg_after.open().unwrap();
        assert!(base_opened.contains("song.bms"));
        assert!(base_opened.contains("01.wav"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
