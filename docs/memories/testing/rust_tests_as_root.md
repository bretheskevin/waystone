# Rust tests run as root

`desktop` `helpers::tests::snapshot_save_dir_returns_err_on_unwritable_dest` expects creating
`/nonexistent_root_xyz` to fail: it fails when the tests run as root (a plain Docker container),
since root can create it. CI runs as a normal user, where it passes. Not a regression.
