//! End-to-end tests for the commands that write a deployment directory.
//!
//! Every run is `--offline` with its own cache directory, which starts with
//! the frozen marketplace data of `tests/fixtures/marketplace/`, so no test
//! touches the network or the developer's real cache.

mod adopt;
mod auth;
mod backup;
mod backup_docker;
mod bench;
mod bench_fresh;
mod bench_series;
mod bench_write;
mod chap;
mod chap_image;
mod chap_stop;
mod chapkit;
mod cleanup;
mod common;
mod components;
mod components_again;
mod dataset;
mod dhis2;
mod dhis2_half_built;
mod dhis2_stand_in;
mod digest;
mod doctor;
mod expose;
#[cfg(unix)]
mod health;
mod help;
mod init;
mod init_again;
mod jobs_api;
mod jobs_show;
mod lock;
mod logs;
mod models;
mod models_add;
mod models_configs;
mod models_configs_edit;
mod models_configs_update;
mod models_dev;
mod models_new;
mod models_remove;
mod models_test;
mod models_test_config;
mod models_test_reason;
mod models_user;
mod platform;
mod preflight;
mod ps;
mod retire;
mod run;
mod run_stop;
mod status;
mod top;
mod update;
mod update_models;
mod volume_owner;
mod volumes;
mod wait;
mod workers;
