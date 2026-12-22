# Test inventory

Generated from `cargo test --all-features -- --list`. Every row must be present at each
gate, either at its current path or at the destination named here (or replaced by an
equivalent named in the ADR). The count may only go up.

## Gate 0 — 120 tests (97 baseline + 23 characterization), 0 skipped

Real-engine tests ran with Robot Framework 7.5.1 (`ROBOTRUN_TEST_PYTHON` set).

| Target | Test | Destination |
|---|---|---|
| `unittests` | `app::tests::characterize_ambiguous_console_names_mark_nothing` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_filter_view_builds_tag_expressions` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_filter_view_fields_reset_and_clear` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_finish_stores_the_outcome_and_chooses_one_of_four_notices` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_initial_filter_narrows_the_tree_and_invalid_keeps_matches` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_only_active_stdout_feeds_live_status` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_output_is_sanitized_truncated_and_bounded` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_progress_status_selection_scope_and_running_test` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_refresh_keeps_existing_selection_and_expansion_and_reassociates_results` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_refresh_key_is_blocked_while_refreshing_or_active` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_rerun_failed_and_run_this_guards` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_rerun_from_the_output_pane_uses_a_fresh_copy_of_the_last_plan` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_review_reports_filter_and_plan_errors_but_still_opens` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_review_scope_cycles_and_updates_the_preview` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_review_while_active_and_start_clears_review_state` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_run_this_targets_every_test_of_the_node_regardless_of_filters` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_start_state_resets_the_previous_run` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_stop_dialog_and_quit_keys` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::characterize_tree_navigation_expansion_and_selection` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::collapse_navigation_and_search_preserve_selection` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::console_progress_marks_live_status_and_running_test_then_flashes` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::family_codes_share_a_column_and_rails_close_each_group` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::filter_popup_previews_then_applies_or_restores_the_workspace` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::invalid_popup_draft_cannot_apply_and_shortcuts_remain_text` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::minus_collapses_everything_onto_the_cursor_family_and_plus_restores` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::output_is_bounded_and_cancel_requires_confirmation` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::pane_shortcuts_keep_the_tree_and_selection_and_switch_focus` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::recursive_selection_has_no_duplicates_and_clears` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::result_association_requires_a_unique_source_identity` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::results_rerun_the_highlighted_test_and_failures_keep_the_selection` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::run_this_targets_the_cursor_without_changing_the_selection` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `app::tests::starting_an_execution_opens_output_in_the_same_workspace` | core tests/session.rs or src/tree.rs (product) / cli keymap tests (key bindings) — Gate 3/4 |
| `unittests` | `execution::progress::tests::current_suite_follows_headers_and_failure_messages_are_ignored` | crates/robotrun-core/src/execution/** (same module) |
| `unittests` | `execution::progress::tests::demo_console_yields_tests_in_their_innermost_suite` | crates/robotrun-core/src/execution/** (same module) |
| `unittests` | `execution::progress::tests::truncated_names_match_by_prefix` | crates/robotrun-core/src/execution/** (same module) |
| `unittests` | `execution::results::tests::final_status_ignores_nested_keyword_status_and_statistics` | crates/robotrun-core/src/execution/** (same module) |
| `unittests` | `execution::results::tests::preserves_literal_entity_text_and_cdata_failure_messages` | crates/robotrun-core/src/execution/** (same module) |
| `unittests` | `execution::results::tests::rejects_invalid_result_hierarchies_and_ambiguous_statuses` | crates/robotrun-core/src/execution/** (same module) |
| `unittests` | `execution::results::tests::rejects_truncated_and_missing_status` | crates/robotrun-core/src/execution/** (same module) |
| `unittests` | `execution::runner::tests::existing_artifacts_are_never_reused_or_overwritten` | crates/robotrun-core/src/execution/** (same module) |
| `unittests` | `execution::runner::tests::live_output_preserves_text_without_terminal_control_sequences` | crates/robotrun-core/src/execution/** (same module) |
| `unittests` | `execution::runner::tests::version_probe_output_is_bounded` | crates/robotrun-core/src/execution/** (same module) |
| `unittests` | `model::tests::codes_split_from_titles` | crates/robotrun-core/src/model/** (same module) |
| `unittests` | `model::tests::ordinary_names_have_no_code` | crates/robotrun-core/src/model/** (same module) |
| `unittests` | `ui::execution::tests::console_highlights_status_words_without_modifying_original_text` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::execution::tests::narrow_console_shrinks_padding_and_clips_rules_to_keep_markers_inline` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::execution::tests::narrow_console_wraps_right_aligned_markers_and_keeps_counts_pending` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::execution::tests::narrow_results_allow_scrolling_the_complete_execution_error` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::execution::tests::narrow_results_stack_complete_status_labels_above_failure_details` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::execution::tests::results_and_execution_adapt_to_short_and_narrow_panes` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::execution::tests::suite_footers_are_recognized_from_below_the_viewport` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::execution::tests::wrapped_console_preserves_unicode_graphemes_tabs_and_original_spacing` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::explorer::tests::a_selection_run_dims_what_it_leaves_out` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::explorer::tests::deep_and_tiny_trees_never_panic` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::explorer::tests::demo_families_render_as_a_tree_with_codes` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::explorer::tests::every_result_colors_its_test_name` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::explorer::tests::highlighting_preserves_unicode_source` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::explorer::tests::long_trees_show_a_scrollbar_and_the_cursor_trail` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::explorer::tests::search_matches_are_emphasised_in_the_tree` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::explorer::tests::search_matches_map_back_to_the_original_label` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::filters::tests::popup_has_apply_cancel_and_visible_tag_counts_at_narrow_sizes` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::filters::tests::tiny_popup_reserves_apply_and_cancel_actions` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::help::tests::tiny_help_keeps_close_hint_visible` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::tests::all_panes_overlays_and_tiny_terminal_render` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::tests::explorer_and_invalid_filter_explain_current_state` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::tests::focus_reads_through_border_shape` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::tests::run_counts_appear_once_and_imply_the_verdict` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::tests::shortcut_keys_have_contrasting_badges_at_wide_and_narrow_widths` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::tests::workspace_preserves_explorer_for_output_and_results` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::theme::tests::accent_defaults_to_the_terminal_foreground` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::theme::tests::colors_come_from_the_terminal_palette` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::theme::tests::every_glyph_is_one_cell_wide` | crates/robotrun-cli/src/ui/** (same module) |
| `unittests` | `ui::theme::tests::flashes_tint_then_settle_and_the_cursor_band_covers_the_row` | crates/robotrun-cli/src/ui/** (same module) |
| `tests/configuration.rs` | `configuration_paths_are_relative_to_opened_project_and_cli_overrides` | crates/robotrun-core/tests/configuration.rs (Gate 1/2) |
| `tests/configuration.rs` | `missing_explicit_config_and_unknown_keys_are_errors` | crates/robotrun-core/tests/configuration.rs (Gate 1/2) |
| `tests/discovery.rs` | `cache_refreshes_changed_and_deleted_files` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `continuation_lines_can_cross_blank_lines_and_comments` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `directory_stamps_track_initializers_without_output_directory_churn` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `discovers_hierarchy_and_inherited_static_metadata_without_imports` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `escaped_identities_are_preserved_for_safe_execution_rejection` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `escaped_tags_are_removed_before_runtime_unescaping` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `excludes_resources_init_outputs_venvs_and_gitignored_paths` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `flags_dynamic_metadata_and_duplicate_normalized_identities` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `ignored_initializers_still_contribute_native_root_context` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `malformed_sections_are_diagnosed_and_non_suites_rejected` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `opening_a_file_does_not_inherit_initializers_above_root` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `parses_tabs_pipes_comments_and_distinct_duplicate_names` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `pipe_literals_and_robot_suite_title_casing_match_native_rules` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `selection_identity_survives_line_insertion_and_tag_removal_precedes_addition` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `static_discovery_matches_robot_7_parser_model` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `tag_index_merges_equivalent_spellings_across_tests` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `tag_removal_character_classes_treat_brackets_and_ranges_correctly` | crates/robotrun-core/tests/discovery.rs |
| `tests/discovery.rs` | `tags_override_default_tags_and_support_glob_removals` | crates/robotrun-core/tests/discovery.rs |
| `tests/execution.rs` | `cancellation_terminates_process_group_and_reports_user_cancellation` | crates/robotrun-core/tests/execution.rs |
| `tests/execution.rs` | `demo_boolean_plan_matches_actual_results_and_legacy_xml` | crates/robotrun-core/tests/execution.rs |
| `tests/execution.rs` | `exact_selection_retains_root_context_wildcards_duplicates_and_paths_with_spaces` | crates/robotrun-core/tests/execution.rs |
| `tests/execution.rs` | `missing_engine_is_actionable` | crates/robotrun-core/tests/execution.rs |
| `tests/filtering.rs` | `all_browsing_fields_combine_without_affecting_selection` | crates/robotrun-core/tests/filtering.rs |
| `tests/filtering.rs` | `expressions_honor_boolean_precedence_and_grouping` | crates/robotrun-core/tests/filtering.rs |
| `tests/filtering.rs` | `rejects_malformed_and_oversized_expressions` | crates/robotrun-core/tests/filtering.rs |
| `tests/filtering.rs` | `tag_names_are_literal_normalized_and_quoted` | crates/robotrun-core/tests/filtering.rs |
| `tests/list_output.rs` | `demo_list_output_applies_tag_and_search_filters` | crates/robotrun-cli/tests/list_output.rs |
| `tests/list_output.rs` | `demo_list_output_matches_the_fixture` | crates/robotrun-cli/tests/list_output.rs |
| `tests/planning.rs` | `additional_args_cannot_override_selection_or_artifacts` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `custom_console_modules_cannot_change_selection` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `discovery_and_confirmation_snapshots_detect_source_changes` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `dynamic_tags_cannot_decide_boolean_execution_scopes` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `fresh_reruns_preserve_selection_and_artifacts` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `generated_output_directories_do_not_invalidate_source_snapshot` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `large_selections_use_native_argument_files_and_fresh_reruns` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `literal_wildcards_spaces_and_python_are_separate_arguments` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `native_argument_file_selects_exact_large_project` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `native_selection_handles_literal_pattern_characters_in_paths` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `refuses_normalized_and_short_full_name_collisions` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `rejects_unicode_casefold_collisions_and_unknown_dynamic_names` | crates/robotrun-core/tests/planning.rs (now `an_ambiguous_name_is_refused_only_when_it_would_run_an_unselected_test` and `names_robot_resolves_are_selected_as_written_and_block_nothing`) |
| `tests/planning.rs` | `resolves_each_scope_without_zero_test_fallback` | crates/robotrun-core/tests/planning.rs |
| `tests/planning.rs` | `run_directories_are_unique_and_stale_selection_is_rejected` | crates/robotrun-core/tests/planning.rs |
| `tests/terminal.rs` | `cancelling_during_launch_kills_the_version_probe` | crates/robotrun-cli/tests/terminal.rs |
| `tests/terminal.rs` | `quitting_during_an_active_run_reaps_the_engine_and_restores_the_terminal` | crates/robotrun-cli/tests/terminal.rs |
| `tests/terminal.rs` | `real_terminal_navigation_input_and_exit_restore_raw_mode` | crates/robotrun-cli/tests/terminal.rs |

## Gate 1/2 — 153 tests (120 from Gate 0 + 33 new), 0 skipped

Generated from `cargo test --workspace --all-features -- --list`. Real-engine tests ran
with Robot Framework 7.5.1 (`ROBOTRUN_TEST_PYTHON` set). Every Gate 0 test exists under
its unchanged name; only the target moved. No test was removed or skipped.

### Moved (old target → new target)

| Old target | Tests | New target |
|---|---|---|
| `unittests` (`robotrun` src/lib.rs) | `execution::progress::tests::*` (3), `execution::results::tests::*` (4), `execution::runner::tests::*` (3), `model::tests::*` (2) | `robotrun-core` unittests (crates/robotrun-core/src/lib.rs) |
| `unittests` (`robotrun` src/lib.rs) | `app::tests::*` (32), `ui::tests::*` (6), `ui::execution::tests::*` (8), `ui::explorer::tests::*` (8), `ui::filters::tests::*` (2), `ui::help::tests::*` (1), `ui::theme::tests::*` (4) | `robotrun` unittests (crates/robotrun-cli/src/lib.rs) |
| `tests/configuration.rs` | `configuration_paths_are_relative_to_opened_project_and_cli_overrides`, `missing_explicit_config_and_unknown_keys_are_errors` (rewritten against `Config::load(input, config_path, &ConfigOverrides)`, same assertions) | crates/robotrun-core/tests/configuration.rs |
| `tests/discovery.rs` | all 18 | crates/robotrun-core/tests/discovery.rs |
| `tests/execution.rs` | all 4 | crates/robotrun-core/tests/execution.rs |
| `tests/filtering.rs` | all 4 | crates/robotrun-core/tests/filtering.rs |
| `tests/planning.rs` | all 14 | crates/robotrun-core/tests/planning.rs |
| `tests/list_output.rs` | all 2 (fixtures moved to crates/robotrun-cli/tests/fixtures/) | crates/robotrun-cli/tests/list_output.rs |
| `tests/terminal.rs` | all 3 | crates/robotrun-cli/tests/terminal.rs |

### New

| Target | Test |
|---|---|
| `robotrun-core` unittests | `model::tests::relative_paths_show_the_root_name_and_keep_outside_paths` |
| crates/robotrun-core/tests/configuration.rs | `toml_sets_every_field` |
| crates/robotrun-core/tests/configuration.rs | `defaults_apply_without_a_configuration_file` |
| crates/robotrun-core/tests/configuration.rs | `relative_paths_resolve_against_an_opened_directory` |
| crates/robotrun-core/tests/configuration.rs | `relative_paths_resolve_against_the_directory_of_an_opened_file` |
| crates/robotrun-core/tests/configuration.rs | `explicit_executable_paths_are_anchored_and_bare_commands_use_path` |
| crates/robotrun-core/tests/configuration.rs | `robot_override_clears_configured_python` |
| crates/robotrun-core/tests/configuration.rs | `python_override_replaces_configured_python_and_keeps_robot` |
| crates/robotrun-core/tests/configuration.rs | `scalar_overrides_replace_configured_values` |
| crates/robotrun-core/tests/configuration.rs | `list_overrides_extend_after_configured_values` |
| crates/robotrun-core/tests/configuration.rs | `explicit_configuration_replaces_the_project_file` |
| crates/robotrun-core/tests/configuration.rs | `example_configuration_parses` |
| crates/robotrun-core/tests/configuration.rs | `unknown_key_is_an_error_naming_the_file` |
| crates/robotrun-core/tests/configuration.rs | `missing_explicit_config_is_an_error` |
| crates/robotrun-core/tests/configuration.rs | `missing_input_is_an_error` |
| crates/robotrun-core/tests/configuration.rs | `invalid_working_directory_is_an_error` |
| crates/robotrun-core/tests/configuration.rs | `icon_style_and_accent_parse_every_variant_like_toml` |
| crates/robotrun-core/tests/configuration.rs | `icon_style_and_accent_reject_unknown_values` |
| crates/robotrun-core/tests/startup.rs | `discover_finds_the_demo_project` |
| crates/robotrun-core/tests/startup.rs | `discover_rejects_a_project_without_executable_tests` |
| crates/robotrun-core/tests/startup.rs | `discover_reports_a_missing_path` |
| crates/robotrun-core/tests/startup.rs | `failed_environment_probe_becomes_a_warning` |
| crates/robotrun-core/tests/dependencies.rs | `core_has_no_ui_dependencies` |
| crates/robotrun-cli/tests/cli_overrides.rs | `every_flag_maps_to_config_overrides` |
| crates/robotrun-cli/tests/cli_overrides.rs | `python_flag_maps_to_config_overrides` |
| crates/robotrun-cli/tests/cli_overrides.rs | `absent_flags_leave_overrides_empty` |
| crates/robotrun-cli/tests/cli_overrides.rs | `non_override_flags_stay_on_the_cli` |
| crates/robotrun-cli/tests/cli_overrides.rs | `robot_conflicts_with_python` |
| crates/robotrun-cli/tests/cli_overrides.rs | `icons_and_accent_accept_every_variant` |
| crates/robotrun-cli/tests/cli_overrides.rs | `invalid_icons_and_accent_values_are_rejected` |
| crates/robotrun-cli/tests/help_output.rs | `help_output_is_unchanged` (fixture captured from the pre-move binary) |
| crates/robotrun-cli/tests/help_output.rs | `invalid_icons_error_is_unchanged` (fixture captured from the pre-move binary) |
| crates/robotrun-cli/tests/help_output.rs | `misspelled_accent_error_suggests_the_value` (fixture captured from the pre-move binary) |

### Skipped

None.

## Gate 3 — 236 tests (153 at Gate 1/2 + 2 protocol + 81 Phase 3), 0 skipped

All Gate 1/2 tests unchanged. The 32 `app.rs` tests still run against the old `App`
(it is replaced in Phase 4); their product behaviour is now also pinned against `Session`
in `crates/robotrun-core/tests/session.rs` under the same names (mapping: ADR 0001 §11).
Engine race/shutdown and end-to-end tests: 20/20 consecutive passes.

New tests:

- `a_missing_engine_fails_to_start_with_an_actionable_message`
- `characterize_ambiguous_console_names_mark_nothing`
- `characterize_filter_view_builds_tag_expressions`
- `characterize_filter_view_fields_reset_and_clear`
- `characterize_finish_stores_the_outcome_and_chooses_one_of_four_notices`
- `characterize_initial_filter_narrows_the_tree_and_invalid_keeps_matches`
- `characterize_only_active_stdout_feeds_live_status`
- `characterize_output_is_sanitized_truncated_and_bounded`
- `characterize_progress_status_selection_scope_and_running_test`
- `characterize_refresh_keeps_existing_selection_and_expansion_and_reassociates_results`
- `characterize_refresh_key_is_blocked_while_refreshing_or_active`
- `characterize_rerun_failed_and_run_this_guards`
- `characterize_rerun_from_the_output_pane_uses_a_fresh_copy_of_the_last_plan`
- `characterize_review_reports_filter_and_plan_errors_but_still_opens`
- `characterize_review_scope_cycles_and_updates_the_preview`
- `characterize_review_while_active_and_start_clears_review_state`
- `characterize_run_this_targets_every_test_of_the_node_regardless_of_filters`
- `characterize_start_state_resets_the_previous_run`
- `characterize_stop_dialog_and_quit_keys`
- `characterize_tree_navigation_expansion_and_selection`
- `collapse_navigation_and_search_preserve_selection`
- `command_begin_filter_edit_snapshots_only_once`
- `command_close_review_keeps_the_selection_and_scope`
- `command_confirm_run_starts_after_run_started_and_launching`
- `command_cycle_scope_without_a_review_changes_only_the_scope`
- `command_review_node_without_tests_has_nothing_to_run`
- `command_set_filter_field_without_begin_edits_the_applied_filter`
- `command_toggle_selection_reaches_hidden_nodes_and_ignores_unknown_keys`
- `command_tree_commands_ignore_unknown_keys`
- `console_progress_marks_live_status_and_running_test_then_flashes`
- `discover_select_plan_run_and_associate_results_on_the_demo`
- `elapsed_is_computed_from_the_instants_passed_in`
- `engine::tests::a_dropped_engine_cancels_its_run_and_exits`
- `engine::tests::a_launch_that_won_the_race_with_cancel_is_kept_and_cancelled`
- `engine::tests::a_panicking_launch_is_reported_as_lost`
- `engine::tests::a_poisoned_discovery_cache_fails_the_refresh`
- `engine::tests::a_run_stream_that_closes_without_finished_is_lost`
- `engine::tests::cancel_while_running_requests_cancellation_once`
- `engine::tests::cancel_with_nothing_active_and_front_end_effects_do_nothing`
- `engine::tests::cancelling_a_launch_that_never_resolves_aborts_it`
- `engine::tests::run_events_are_forwarded_and_the_handle_is_dropped_after_finished`
- `engine::tests::shutdown_completes_when_the_front_end_stopped_draining`
- `engine::tests::shutdown_gives_up_on_a_launch_after_the_grace_period`
- `engine::tests::shutdown_gives_up_on_a_run_that_never_finishes`
- `engine::tests::start_failures_are_reported_with_their_full_context`
- `event_cancel_failed_clears_quit_after_cancel`
- `event_finished_reports_changed_statuses_then_ends_then_exits_after_quit`
- `event_launched_moves_a_launching_run_to_running`
- `event_refresh_failed_ends_the_refresh`
- `event_refreshed_during_a_filter_edit_restores_against_the_new_project`
- `event_refreshed_with_an_invalid_draft_rebuilds_with_the_last_valid_filter`
- `event_start_cancelled_measures_elapsed_from_now_and_exits_after_quit`
- `event_start_failed_closes_the_prompt_records_the_error_and_exits_after_quit`
- `event_start_lost_and_run_lost_end_the_run_without_exiting`
- `fake::a_run_reports_launched_then_its_output_then_finished`
- `fake::cancelling_a_run_finishes_it_as_cancelled_and_kills_it`
- `fake::cancelling_during_launch_kills_the_version_probe`
- `fake::shutdown_reaps_a_running_engine`
- `fake::shutdown_waits_for_a_pending_launch_then_reaps_its_run`
- `filter_popup_previews_then_applies_or_restores_the_workspace`
- `invalid_popup_draft_cannot_apply_and_shortcuts_remain_text`
- `minus_collapses_everything_onto_the_cursor_family_and_plus_restores`
- `output_is_bounded_and_cancel_requires_confirmation`
- `protocol::tests::only_start_cancel_and_refresh_are_engine_effects`
- `protocol::tests::operators_append_their_tokens`
- `real_robot_run_finishes_with_its_results`
- `recursive_selection_has_no_duplicates_and_clears`
- `refresh_reports_the_rediscovered_project_or_the_failure`
- `refresh_round_trips_through_the_engine`
- `result_association_requires_a_unique_source_identity`
- `results_rerun_the_highlighted_test_and_failures_keep_the_selection`
- `run_this_targets_the_cursor_without_changing_the_selection`
- `starting_an_execution_opens_output_in_the_same_workspace`
- `tree::tests::expanding_a_test_key_is_kept_like_any_other_key`
- `tree::tests::family_codes_share_a_column_and_rails_close_each_group`
- `tree::tests::generation_changes_only_when_rows_are_rebuilt`
- `tree::tests::new_expands_every_group_and_directories_collect_their_tests`
- `tree::tests::parent_row_is_the_nearest_shallower_row_above`
- `tree::tests::refocus_keeps_a_visible_key_else_clamps_the_previous_row`
- `tree::tests::replace_project_keeps_expanded_and_new_groups_start_collapsed`
- `tree::tests::root_row_is_the_depth_zero_row_at_or_above_the_clamped_row`
- `tree::tests::row_and_row_of_address_visible_rows_only`
- `tree::tests::rows_follow_the_matching_tests`

## Gate 4 — 253 tests (236 at Gate 3 + 17 new), 0 skipped

The TUI runs on `Session` and `Engine`. Every Gate 3 test exists under its unchanged name
(`--list` compared before and after); none was removed. The 32 `app::tests::*` tests moved
to crates/robotrun-cli/src/app/tests.rs and now drive the session through keys, commands
and engine events, reading product state through `app.session`; assertions keep their
meaning. One assertion changed by design: a confirmed run is active at once (ADR 0001 §3),
not after the launch. The `ui::*` render tests keep their assertions; only their setup
reaches state through commands and events. In `narrow_console_wraps_right_aligned_markers_and_keeps_counts_pending`
the session clears earlier results when a run starts, so the stale results the old setup
injected under an active run cannot exist. PTY tests: 10/10 consecutive passes.
Real-engine tests ran with Robot Framework 7 (`ROBOTRUN_TEST_PYTHON` set).

New tests:

- `app::tests::apply_returns_only_engine_work_and_exit`
- `app::tests::dialog_scroll_moves_in_a_review_and_resets_when_one_opens`
- `app::tests::expansion_keys_reset_the_inspector_even_when_nothing_is_rebuilt`
- `app::tests::help_scrolls_and_closes_and_tree_paging_clamps`
- `app::tests::notice_text_words_every_notice_like_the_pre_core_tui`
- `app::tests::pane_keys_scroll_the_focused_pane`
- `app::tests::rebuilds_keep_the_focused_row_and_reset_the_inspector`
- `app::tests::release_events_are_ignored`
- `app::tests::run_effects_reset_per_run_view_state_and_show_the_output`
- `app::tests::search_field_edits_the_applied_filter_without_a_draft`
- `cancelling_a_running_test_stops_robot_and_reports_it` (crates/robotrun-cli/tests/end_to_end.rs)
- `filter_select_review_run_and_rerun_failures_through_the_keymap` (crates/robotrun-cli/tests/end_to_end.rs)
- `quitting_with_ctrl_c_during_a_run_reaps_the_engine` (crates/robotrun-cli/tests/terminal.rs)
- `ui::keymap_tests::every_key_in_each_shortcut_bar_has_a_case_in_that_context`
- `ui::keymap_tests::every_key_in_the_help_screen_has_a_case`
- `ui::keymap_tests::every_shortcut_sends_its_commands_and_changes_only_its_view_state`
- `ui::render_tests::every_view_pane_overlay_and_dialog_renders_its_key_text_at_every_size`

## Gate 5 — robotrun-gui: 25 tests (23 at the GUI merge + 2 parity), 0 skipped

> Removed: the GPUI crate and these tests were deleted with the GPUI front-end.

The 253 tests outside the GUI are unchanged. The GUI crate is outside `default-members`;
run it with `cargo test -p robotrun-gui`. Every GUI test:

- `an_invalid_tag_expression_disables_apply_and_cancel_restores`
- `cancel_during_a_run_asks_then_routes_cancel`
- `clicking_a_checkbox_sends_toggle_selection`
- `closing_an_idle_window_reaps_the_engine`
- `closing_during_a_run_asks_first`
- `fake::dropping_the_bridge_also_reaps_the_run`
- `fake::shutdown_reaps_the_run_and_joins_the_runtime_thread`
- `normalise_collapses_only_consecutive_edits_of_one_field`
- `refresh_round_trips_through_the_runtime_thread`
- `run_selected_shows_the_plan_and_confirm_starts_it`
- `tests::flags_map_to_config_overrides`
- `the_tree_renders_exactly_core_visible_rows`
- `tui_and_gui_drive_the_core_identically`
- `typing_a_search_filters_live`
- `view_model::tests::apply_is_enabled_only_for_a_valid_expression`
- `view_model::tests::cancel_tags_resyncs_the_inputs_from_the_restored_filter`
- `view_model::tests::every_notice_has_gui_text`
- `view_model::tests::every_ui_action_maps_to_its_commands`
- `view_model::tests::focusing_the_tags_box_during_an_edit_sends_nothing`
- `view_model::tests::progress_text_counts_and_times_the_run`
- `view_model::tests::review_view_shows_the_plan_or_why_it_is_blocked`
- `view_model::tests::route_view_switches_tabs_and_closes_on_exit`
- `view_model::tests::status_roles_map_statuses_and_running`
- `view_model::tests::tree_row_checkbox_is_all_some_or_none`
- `view_model::tests::tree_rows_follow_core_visible_nodes_and_split_codes`

## Gate 6 — 255 tests outside the GUI (253 at Gate 4 + 2 new) and 25 GUI tests, 0 skipped

Every Gate 4 name is present (`--list` compared). Added after the independent review
(ADR 0001 §14):

- `ending_a_run_closes_a_cancel_prompt_reopened_meanwhile` (crates/robotrun-core/tests/session.rs)
- `verdict_ranks_the_run_and_treats_robot_error_codes_as_execution_errors` (crates/robotrun-core/tests/session.rs)

Changed: `cancelling_during_launch_kills_the_version_probe` (core) and
the PTY test of the same name wait for the probe's process group to
disappear instead of checking once; `shutdown_waits_for_a_pending_launch_then_reaps_its_run`
uses a 3 s probe; the GUI's `progress_text_counts_and_times_the_run` expects the verdict
("Failed") instead of "Idle" once the run has finished.

## ADR 0002 Gate 1 — 398 tests outside the GUI (255 at Gate 6 + 144 new − 1 renamed) and 25 GUI tests, 0 skipped

Real-engine tests ran with Robot Framework 7.5.1 and 7.0.1 (`ROBOTRUN_TEST_PYTHON`), 398/398 each.
Every Gate 6 name is present except one rename:

- `example_configuration_parses` → `default_file_parses_to_the_built_in_defaults` (`robotrun.example.toml` is removed; ADR 0002 D1)

New (Phase 0 skeleton, 1a config and state, 1b environments, 1c history and merge, 1d syntax):

- `a_bad_tui_key_fails_before_any_terminal_setup`
- `a_cli_executable_wins_and_never_prompts`
- `a_corrupt_or_unreadable_state_file_is_the_default_with_a_warning`
- `a_dotenv_file_is_not_an_environment_but_a_venv_named_env_is`
- `a_failed_save_leaves_no_temporary_file`
- `a_finished_run_becomes_the_viewed_entry_and_is_recorded`
- `a_later_failure_wins_with_rebot_beside_the_robot_command`
- `a_later_pass_wins_and_tests_only_in_the_first_run_are_kept`
- `a_missing_state_file_is_the_default_without_a_warning`
- `a_new_run_directory_takes_the_first_free_counter_and_is_not_created`
- `a_pick_replaces_a_cli_override`
- `a_project_robotrun_toml_is_ignored`
- `a_project_robotrun_toml_is_not_read`
- `a_remembered_choice_a_default_or_one_candidate_does_not_prompt`
- `a_remembered_environment_that_is_gone_falls_through_and_is_kept`
- `a_rescan_keeps_runs_finished_but_not_yet_recorded`
- `a_run_in_an_environment_sees_its_virtual_env_and_scripts_first_on_path`
- `a_viewed_run_that_cannot_be_loaded_is_reported`
- `assignments`
- `authentication_fixture`
- `body_settings`
- `comment_sections_and_lines_before_any_header`
- `comments`
- `configuration_command_flags_parse_and_combine_sensibly`
- `configuration_errors_name_file_line_and_key_and_exit_before_discovery`
- `configured_search_paths_are_venvs_or_directories_of_venvs`
- `continuation_keeps_the_previous_context`
- `control_words`
- `data_validation_fixture`
- `deleting_runs_asks_first_then_forgets_them`
- `dirs::tests::a_missing_home_leaves_relative_paths`
- `dirs::tests::absolute_xdg_variables_win_and_empty_or_relative_ones_are_ignored`
- `dirs::tests::defaults_live_under_home`
- `dirs::tests::tilde_expands_only_as_a_leading_component`
- `engine::environments::tests::at_most_the_parallelism_limit_probes_run_at_once`
- `engine::environments::tests::only_the_latest_environment_check_answers`
- `engine::environments::tests::probes_are_cached_until_the_next_discovery`
- `engine::history::tests::only_run_directories_are_deletable`
- `engine::history::tests::recording_stamps_the_start_as_now_minus_elapsed`
- `engine::tests::job_events_are_emitted_in_order_and_a_panicking_job_reports_nothing`
- `engine::tests::shutdown_waits_briefly_for_pending_jobs_then_aborts_them`
- `engine_jobs_scan_load_record_pin_and_delete_runs`
- `engine_saves_land_in_request_order`
- `environments::tests::a_missing_interpreter_fails_the_probe`
- `environments::tests::discovery_input_expands_search_paths_and_implies_configured`
- `environments::tests::interpreters_live_in_the_platform_scripts_directory`
- `environments::tests::probe_output_beyond_the_limit_is_rejected`
- `environments::tests::probe_output_is_parsed_into_versions_or_a_failure`
- `environments::tests::sources_serialize_in_lowercase`
- `environments::tests::versions_start_with_a_digit_and_have_no_spaces`
- `every_fixture_line_is_covered_and_names_follow_headers`
- `every_source_is_found_in_display_order_and_deduplicated`
- `executable_overrides_and_the_loaded_file_are_recorded`
- `execution::results::tests::robot_7_timing_is_read_from_final_statuses_and_garbage_is_absent`
- `execution::runner::tests::a_virtual_env_puts_its_scripts_directory_first_on_path`
- `expansion_changes_save_the_collapsed_groups`
- `front_end_sections_are_kept_raw`
- `global_configuration_fields_have_their_defaults`
- `history::tests::entries_name_their_artifacts_and_read_pin_and_sources_from_the_sidecar`
- `history::tests::env_records_carry_the_probed_versions`
- `history::tests::rebot_is_found_beside_the_robot_command`
- `history::tests::run_directory_names_are_unique_within_a_parent`
- `history::tests::sidecars_read_with_unknown_and_missing_keys`
- `history::tests::utc_civil_time_and_rfc3339_match_known_instants`
- `history_dir_expands_project_and_tilde_and_keeps_absolute_paths`
- `history_round_trips_through_session_and_engine`
- `if_else_if_else`
- `in_section_sets_only_the_section`
- `init_and_resource_fixtures`
- `init_config_follows_config_and_home`
- `init_config_writes_the_default_file_and_refuses_to_overwrite_it`
- `merge_plans_run_rebot_over_sources_oldest_first`
- `merging_opens_a_rebot_review_that_starts_like_a_run`
- `missing_directories_find_nothing_and_variables_redirect_sources`
- `names_with_embedded_variables_and_a_body_on_the_name_row`
- `never_panics_and_always_covers_the_line`
- `only_included_sources_are_searched_and_display_order_is_kept`
- `pinning_updates_the_sidecar_and_reports_it`
- `pipes`
- `print_config_shows_the_file_and_the_effective_values`
- `print_config_shows_the_source_and_the_effective_tui_section`
- `print_effective_round_trips`
- `probing::a_hanging_probe_times_out_and_is_killed`
- `probing::an_interpreter_with_robot_reports_both_versions`
- `probing::an_interpreter_without_robot_reports_its_python`
- `probing::garbage_output_fails_the_probe`
- `probing::the_engine_discovers_and_probes_each_interpreter`
- `protocol::tests::history_state_and_environment_work_is_engine_work_and_the_prompt_is_not`
- `prune_candidates_spare_pinned_merged_and_source_runs`
- `quit_saves_the_state_before_exit`
- `refreshing_keeps_probes_and_reports_what_was_found`
- `rerunning_failures_reads_the_viewed_run`
- `reset_shows_a_neutral_tree_is_persisted_and_survives_a_rescan`
- `restore_adopts_the_project_state`
- `restore_collapses_the_remembered_groups_that_still_exist`
- `restore_reports_the_state_warning_and_startup_notices_in_order`
- `retention_prunes_when_a_run_starts_and_only_when_needed`
- `right_after_finished_the_viewed_run_is_the_session_run`
- `robot_7_results_carry_test_and_suite_timing`
- `run_directory_names_are_sortable_local_time_with_a_counter`
- `save_creates_directories_writes_atomically_and_round_trips`
- `scanning_lists_runs_newest_first_and_never_fails_because_of_one`
- `section_headers_are_case_space_and_number_insensitive`
- `selecting_during_a_run_is_refused`
- `selecting_saves_notifies_checks_and_plans_in_the_environment`
- `set_frontend_state_saves_once_per_change`
- `settings_section`
- `several_environments_with_robot_prompt_exactly_once`
- `sidecars_round_trip_atomically_and_read_unknown_keys_and_newer_formats`
- `startup_restore_reads_the_project_state_and_notices_an_ignored_project_file`
- `state::tests::fnv1a_matches_the_reference_vectors`
- `state::tests::names_keep_only_portable_characters`
- `state::tests::project_state_files_are_named_after_the_canonical_root`
- `state::tests::project_state_reads_partial_files_and_round_trips`
- `state_file_names_are_stable`
- `state_save_failures_are_reported`
- `syntax_errors_name_file_and_line`
- `system_integration_fixture`
- `tabs_and_whitespace`
- `templates`
- `test_plans_are_runs_without_a_virtual_environment`
- `the_cli_executable_is_the_initial_environment`
- `the_configured_default_matches_by_name_or_by_path`
- `the_default_file_holds_the_default_tui_section`
- `the_default_file_lives_under_the_config_home`
- `the_first_project_venv_with_robot_wins_after_its_probes`
- `the_remembered_environment_resolves_once_discovered`
- `the_same_environment_reached_twice_is_listed_once_by_its_first_source`
- `the_test_python_reports_robot_framework`
- `tui_config_errors_name_file_line_and_key`
- `tui_config_reads_every_key_and_flags_override_icons_and_accent`
- `unknown_keys_in_every_section_name_file_line_and_key`
- `unknown_state_keys_are_ignored`
- `variables_inside_cells`
- `variables_section`
- `venvs_sharing_a_base_interpreter_stay_distinct_and_symlinked_roots_merge`
- `viewing_another_run_changes_the_statuses_the_tree_shows`
- `without_a_project_venv_with_robot_the_active_one_then_path_is_used`
- `without_a_state_path_nothing_is_saved`
- `without_restore_or_discovery_the_configured_command_is_used`
- `without_restore_runs_are_viewed_but_not_recorded_or_pruned`
- `without_restore_there_is_no_history_state_or_environment`
- `wrong_types_name_file_line_and_key`

## ADR 0002 Gate 2a — 415 tests outside the GUI (398 + 17 new) and 25 GUI tests, 0 skipped

Every Gate 1 name is present; 16 moved module with their code: `ui::execution::tests::*` → `ui::output::tests::*`, `ui::explorer::tests::*` → `ui::tree::tests::*` (tree rows) or `ui::source::tests::highlighting_preserves_unicode_source`. Bodies adapted to the new chrome are listed in ADR 0002 §10. New:

- `app::layout::tests::a_saved_layout_is_restored_and_not_sent_back`
- `app::layout::tests::an_automatic_split_stacks_below_one_hundred_columns`
- `app::layout::tests::layout_keys_persist_only_when_the_saved_view_changes`
- `app::layout::tests::zoom_maximises_the_focused_pane_and_restores_the_mode`
- `app::picker::tests::matching_is_a_case_insensitive_subsequence`
- `ui::chrome::tests::durations_and_ages_read_at_a_glance`
- `ui::chrome::tests::truncation_marks_what_it_cut`
- `ui::invariant_tests::a_failed_run_toasts_its_failures_and_where_to_look`
- `ui::invariant_tests::a_long_toast_keeps_the_mode_the_first_keys_and_help`
- `ui::invariant_tests::error_toasts_stay_red_until_the_next_key`
- `ui::invariant_tests::every_fact_has_one_home_in_every_state_layout_and_size`
- `ui::invariant_tests::info_toasts_sit_right_in_the_footer_and_fade_after_four_seconds`
- `ui::invariant_tests::the_header_counts_are_the_run_aggregate`
- `ui::keymap::tests::every_context_has_bindings_and_no_key_is_bound_twice_in_one`
- `ui::layout::tests::centred_rectangles_fit_inside_their_area`
- `ui::layout::tests::modes_place_the_panes_and_one_pane_modes_follow_focus`
- `ui::output::tests::console_highlights_status_words_without_modifying_original_text`
- `ui::output::tests::narrow_console_shrinks_padding_and_clips_rules_to_keep_markers_inline`
- `ui::output::tests::narrow_console_wraps_right_aligned_markers_and_keeps_counts_pending`
- `ui::output::tests::narrow_results_allow_scrolling_the_complete_execution_error`
- `ui::output::tests::narrow_results_stack_complete_status_labels_above_failure_details`
- `ui::output::tests::results_and_execution_adapt_to_short_and_narrow_panes`
- `ui::output::tests::suite_footers_are_recognized_from_below_the_viewport`
- `ui::output::tests::wrapped_console_preserves_unicode_graphemes_tabs_and_original_spacing`
- `ui::source::tests::banners_wrap_at_spaces_within_the_width`
- `ui::source::tests::highlighting_preserves_unicode_source`
- `ui::tree::tests::a_selection_run_dims_what_it_leaves_out`
- `ui::tree::tests::deep_and_tiny_trees_never_panic`
- `ui::tree::tests::demo_families_render_as_a_tree_with_codes`
- `ui::tree::tests::every_result_colors_its_test_name`
- `ui::tree::tests::long_trees_show_a_scrollbar_and_the_cursor_trail`
- `ui::tree::tests::search_matches_are_emphasised_in_the_tree`
- `ui::tree::tests::search_matches_map_back_to_the_original_label`

## ADR 0002 Gate 2b — 487 tests outside the GUI (415 + 72 new) and 25 GUI tests, 0 skipped

Every Gate 2a name is present. Bodies changed: `ui::source::tests::highlighting_preserves_unicode_source` (covers highlighting on and off with the new signature); `tests/environments.rs::probing::a_hanging_probe_times_out_and_is_killed` (1.5 s probe timeout; a shell killed before writing its pid passes). New:

- `app::history::tests::a_merge_with_fewer_than_two_marks_is_the_core_s_to_refuse`
- `app::history::tests::d_deletes_the_marks_else_the_cursor_and_a_delete_clears_the_marks`
- `app::history::tests::enter_views_space_marks_m_merges_p_pins`
- `app::history::tests::marks_clear_once_a_merge_starts`
- `app::history::tests::moving_the_cursor_loads_only_runs_that_are_not_loaded`
- `app::history::tests::o_and_capital_o_open_existing_artifacts_and_explain_missing_ones`
- `app::history::tests::the_cursor_and_marks_follow_the_history_as_it_shrinks`
- `app::history::tests::the_detail_scrolls_filters_and_returns_to_the_list`
- `app::history::tests::the_opener_passes_the_path_as_one_argument_never_through_a_shell`
- `app::picker::tests::a_query_keeps_groups_in_source_order_with_their_best_matches_first`
- `app::picker::tests::enter_selects_the_environment_or_the_path_command`
- `app::picker::tests::fuzzy_prefers_prefixes_runs_and_word_starts_over_scattered_hits`
- `app::picker::tests::paths_below_the_project_read_relative`
- `app::picker::tests::rescan_asks_the_core_and_keeps_the_picker_open`
- `app::picker::tests::rows_are_grouped_in_source_order_with_path_last`
- `app::picker::tests::the_cursor_moves_over_rows_only_and_wraps`
- `app::picker::tests::the_cursor_starts_on_the_environment_in_use`
- `app::picker::tests::the_picker_opens_during_a_run_but_selecting_is_locked`
- `app::picker::tests::typing_filters_and_jumps_to_the_best_match_and_erasing_returns`
- `ui::history::tests::a_merge_names_its_sources_once_oldest_first`
- `ui::history::tests::ages_read_from_the_app_clock`
- `ui::history::tests::an_empty_history_invites_a_review`
- `ui::history::tests::artifacts_close_the_detail_with_their_keys`
- `ui::history::tests::broken_rows_say_why_dimly`
- `ui::history::tests::messages_wrap_to_two_lines_and_flow_breaks_between_pieces`
- `ui::history::tests::narrow_rows_drop_the_environment_then_cut_the_scope_but_keep_pin_and_merge`
- `ui::history::tests::rows_show_every_column_when_wide`
- `ui::history::tests::the_delete_confirmation_lists_directories_and_merged_runs_that_lose_a_source`
- `ui::history::tests::the_detail_groups_tests_by_suite_and_keeps_two_lines_of_a_message`
- `ui::history::tests::the_detail_says_when_results_load_or_cannot`
- `ui::history::tests::the_detail_scrolls_with_a_scrollbar_and_clamps`
- `ui::history::tests::the_merge_review_lists_its_sources_oldest_first`
- `ui::history::tests::tiny_areas_never_panic`
- `ui::history::tests::viewed_and_marked_runs_carry_their_markers_in_accent`
- `ui::history::tests::x_shows_failures_only_with_a_calm_empty_state`
- `ui::picker::tests::a_failed_probe_says_why_on_the_cursor_row`
- `ui::picker::tests::empty_states_say_where_robotrun_looked`
- `ui::picker::tests::long_lists_scroll_with_the_cursor_and_a_scrollbar`
- `ui::picker::tests::long_paths_keep_their_start_and_environment_directory`
- `ui::picker::tests::matched_characters_are_highlighted`
- `ui::picker::tests::narrow_terminals_cut_long_paths_in_the_middle`
- `ui::picker::tests::pending_probes_spin_and_finished_ones_settle`
- `ui::picker::tests::rows_sit_under_their_source_headings_with_home_as_tilde`
- `ui::picker::tests::rows_without_robot_are_dim_but_selectable`
- `ui::picker::tests::the_current_row_is_marked_and_the_cursor_starts_there`
- `ui::picker::tests::the_modal_fits_narrow_and_wide_terminals`
- `ui::picker::tests::tiny_areas_never_panic`
- `ui::source::tests::an_inherited_template_makes_body_rows_data`
- `ui::source::tests::banner_messages_wrap_to_three_rows_at_most`
- `ui::source::tests::banners_show_the_status_duration_and_message`
- `ui::source::tests::groups_list_their_failures_without_repeating_the_selection_count`
- `ui::source::tests::highlighting_off_draws_plain_text`
- `ui::source::tests::inherited_setup_shows_only_when_the_body_has_none`
- `ui::source::tests::meta_shows_inherited_tags_but_not_explicit_ones_or_documentation`
- `ui::source::tests::scrolling_is_clamped_to_the_last_screenful`
- `ui::source::tests::tabs_and_wide_characters_keep_their_width_and_overflow_ends_in_an_ellipsis`
- `ui::source::tests::the_banner_follows_the_viewed_runs_result`
- `ui::source::tests::the_gutter_numbers_source_lines_from_the_tests_first_line`
- `ui::source::tests::tiny_areas_never_panic`
- `ui::source::tests::tokens_take_their_design_styles`
- `ui::tree::tests::a_root_over_ten_thousand_tests_aggregates_in_one_pass`
- `ui::tree::tests::aggregates_are_reused_until_a_status_changes`
- `ui::tree::tests::deep_directories_with_every_option_never_panic`
- `ui::tree::tests::durations_are_compact`
- `ui::tree::tests::every_status_kind_has_its_glyph_in_the_status_column`
- `ui::tree::tests::groups_aggregate_the_worst_status`
- `ui::tree::tests::narrow_rows_truncate_the_name_before_the_duration`
- `ui::tree::tests::nerd_icons_keep_the_columns`
- `ui::tree::tests::selection_marks_none_partial_and_full`
- `ui::tree::tests::slow_durations_use_the_foreground_and_can_be_hidden`
- `ui::tree::tests::tests_left_out_of_the_viewed_run_fade_but_keep_their_column`
- `ui::tree::tests::the_cursor_row_is_a_band_or_a_gutter_bar`

## ADR 0002 Gate 3 — 517 tests outside the GUI (487 + 30 new) and 25 GUI tests, 0 skipped

Every Gate 2b name is present. Bodies changed: `tests/terminal.rs` (4 tests, the PTY harness moved to `tests/common/mod.rs`; `spawn` takes the isolated home); `config_commands::a_bad_tui_key_fails_before_any_terminal_setup` (reads the master before closing the slave — on macOS closing the last slave discards unread output); `environments.rs` remembered-choice assertion (`robot_command_picked()` after picking the PATH row); `ui::tree::tests::selection_marks_none_partial_and_full` and the nerd-icon tree test (`icons.partial`); the `app::picker` toast assertion ("Using X · Robot 7.1.1"); the `header_counts` helper in `ui::invariant_tests` (finds the first of ✓✗↷). New (`tests/flows.rs` drives the release binary on a PTY with real Robot):

- `a_picked_environment_is_remembered_across_launches_and_recorded_by_its_runs`
- `app::picker::tests::a_rescan_keeps_the_cursor_on_the_same_environment`
- `app::picker::tests::the_first_run_prompt_keeps_a_query_being_typed`
- `app::tests::a_rerun_of_failures_is_recorded_as_a_rerun`
- `app::tests::a_review_is_not_toasted_the_dialog_says_it`
- `config::tests::the_include_comment_says_the_order_is_fixed`
- `deleting_a_run_asks_first_and_removes_exactly_that_directory`
- `execution::planner::tests::scope_labels_are_short_enough_for_a_history_row`
- `execution::runner::tests::a_failed_version_check_names_the_exit_code_plainly`
- `execution::runner::tests::exits_read_as_words_not_debug_values`
- `first_launch_opens_the_explorer_and_quitting_saves_state_only_in_the_isolated_home`
- `print_config_reads_the_initialized_file_as_the_built_in_defaults`
- `rerunning_failures_then_merging_replaces_the_failure_and_keeps_native_artifacts`
- `reset_is_remembered_and_deletes_nothing`
- `session::environments::tests::a_picked_path_row_is_remembered_and_used_without_a_prompt`
- `session::environments::tests::runs_record_the_interpreter_or_command_the_cli_chose`
- `session::environments::tests::scanning_lasts_from_each_discovery_to_its_answer`
- `session::environments::tests::the_cli_executable_wins_over_a_remembered_path_row`
- `session::environments::tests::the_robot_command_warning_shows_only_when_runs_fall_back_to_it`
- `session::environments::tests::without_a_discovery_nothing_is_ever_scanning`
- `startup::tests::discovery_picks_the_environment_unless_the_cli_or_the_config_says_otherwise`
- `startup::tests::the_command_warning_is_the_failed_check`
- `the_picker_lists_project_and_virtualenvwrapper_environments_of_the_home`
- `ui::chrome::tests::a_toast_drops_its_asides_before_it_is_cut`
- `ui::filters::tests::the_legend_leaves_the_footers_keys_to_the_footer`
- `ui::invariant_tests::a_narrow_footer_keeps_the_failure_count_and_drops_the_toast_asides`
- `ui::invariant_tests::the_header_leaves_zero_counts_out_like_history_rows`
- `ui::keymap::tests::enter_says_merge_for_a_merge_review_and_run_otherwise`
- `ui::picker::tests::a_scan_under_way_spins_instead_of_saying_nothing_was_found`
- `ui::source::tests::groups_say_why_the_environment_in_use_may_not_run`

## ADR 0002 Gate 4 — 574 tests outside the GUI (517 + 58 new − 1 renamed) and 25 GUI tests, 0 skipped

Every Gate 3 name is present except one rename: `dirs::tests::a_missing_home_leaves_relative_paths` → `dirs::tests::a_missing_home_derives_no_relative_paths` (the reviewed behaviour changed: no relative paths without a home). Bodies changed (ADR 0002 §13): `tests/history.rs::scanning_lists_runs_newest_first_and_never_fails_because_of_one` (run-pattern names; foreign directories are not listed); `engine::history::tests::only_run_directories_are_deletable` (a named non-run directory is not deletable); `engine::history::tests::recording_stamps_the_start_as_now_minus_elapsed` (write ticket); `tests/configuration.rs::history_dir_expands_project_and_tilde_and_keeps_absolute_paths` (`<name>-<hash>`); `tests/environments.rs::the_test_python_reports_robot_framework` (30 s test timeout); `tests/merge.rs::a_later_failure_wins_with_rebot_beside_the_robot_command` (absolute interpreter); `engine::environments::tests::at_most_the_parallelism_limit_probes_run_at_once` (test-only probe timeout, 30 s gate); `config_commands::print_config_shows_the_file_and_the_effective_values` (`runs/empty-<hash>`); `cli_overrides` TUI config tests (`notify`); `tests/configuration.rs::default_file_parses_to_the_built_in_defaults` (key count); `ui::keymap_tests` (delete confirmation `y` only, scroll keys); `app::history::tests::d_deletes_the_marks_else_the_cursor_and_a_delete_clears_the_marks` (waits out the 150 ms pause); `ui::history::tests::the_delete_confirmation_lists_directories_and_merged_runs_that_lose_a_source` (new foot); three `tests/terminal.rs` stop-dialog checks (wait for the dialog); `tests/flows.rs` delete flow (pause, typeahead check) and interpreter resolution; `tests/list_output.rs` (isolated home). New:

- `a_default_or_remembered_choice_that_matches_nothing_does_not_stop_the_prompt`
- `a_long_line_of_unclosed_variables_tokenizes_in_linear_time`
- `a_pending_delete_emptied_by_another_delete_is_dismissed`
- `a_pinned_run_whose_sidecar_has_one_bad_value_is_never_pruned`
- `a_terminating_signal_during_a_run_reaps_the_engine_and_restores_the_terminal`
- `an_active_merges_sources_cannot_be_deleted`
- `app::history::tests::o_never_opens_a_symbolic_link_or_a_file_outside_the_run`
- `app::mouse::tests::a_click_on_a_history_row_moves_its_cursor_like_a_key`
- `app::mouse::tests::a_click_on_a_tab_title_shows_that_tab`
- `app::mouse::tests::a_click_on_a_tree_row_moves_the_cursor_there_and_focuses_the_explorer`
- `app::mouse::tests::modals_ignore_clicks_and_the_wheel_scrolls_only_their_lists`
- `app::mouse::tests::the_wheel_scrolls_the_delete_confirmation_and_a_click_cannot_answer_it`
- `app::mouse::tests::the_wheel_scrolls_the_pane_under_the_pointer`
- `app::mouse::tests::without_tui_mouse_every_event_is_ignored`
- `app::picker::tests::a_paste_joins_the_picker_query`
- `app::picker::tests::the_first_run_prompt_waits_until_no_text_field_is_in_edit`
- `app::tests::a_finished_run_rings_or_notifies_only_as_configured`
- `app::tests::a_paste_reaches_a_text_field_only_and_never_acts_as_keys`
- `app::tests::shift_y_in_source_copies_the_result_message`
- `app::tests::the_delete_confirmation_answers_y_only_and_not_right_after_it_opens`
- `app::tests::y_copies_the_long_name_or_the_run_directory_over_osc_52`
- `app::tests::y_never_puts_control_characters_on_the_clipboard`
- `bracketed_paste_reaches_the_search_only_and_ends_with_the_session`
- `cli::tests::list_output_escapes_control_characters_only_on_a_terminal`
- `dirs::tests::a_missing_home_derives_no_relative_paths`
- `dirs::tests::the_account_home_comes_from_the_password_database`
- `environments::tests::home_sources_are_not_searched_without_a_known_home`
- `environments::tests::relative_search_paths_are_inside_the_project`
- `history::tests::only_robotrun_run_names_are_run_directories`
- `list_output_on_a_terminal_escapes_control_characters`
- `mouse_capture_follows_the_config_and_is_released_on_exit`
- `only_a_panic_on_the_ui_thread_restores_the_terminal`
- `pin_read_backs_that_arrive_out_of_order_are_ignored`
- `piped_list_output_keeps_the_bytes_of_names_and_tags`
- `probing::a_robot_module_where_the_probe_runs_is_not_imported`
- `probing::the_probe_runs_in_the_interpreters_directory`
- `projects_with_the_same_name_get_their_own_history_directory`
- `prune_candidates_spare_runs_without_a_readable_sidecar`
- `quitting_does_not_wait_for_blocking_work_that_never_ends`
- `retention_and_deletion_never_touch_directories_robotrun_did_not_name`
- `sidecar_writes_of_one_run_land_in_the_order_requested`
- `sidecars_that_are_not_small_regular_files_are_not_read`
- `syntax::tests::bracket_tables_agree_with_closing_searches`
- `the_history_directory_must_be_a_directory_of_its_own`
- `ui::chrome::tests::a_long_environment_name_is_shortened_in_the_middle_before_it_goes`
- `ui::history::tests::the_delete_confirmation_lists_every_directory_scrolls_and_counts_every_pinned_run`
- `ui::history::tests::y_waits_for_a_terminal_large_enough_to_show_what_is_deleted`
- `ui::keymap::tests::altgr_characters_type_and_bind_like_plain_ones`
- `ui::mouse::tests::a_cell_hits_the_innermost_region_drawn_there`
- `ui::osc::tests::a_notification_is_osc_9_without_control_characters`
- `ui::osc::tests::base64_matches_the_rfc_4648_vectors`
- `ui::osc::tests::copy_is_osc_52_and_caps_its_payload_at_a_character_boundary`
- `ui::osc::tests::the_clipboard_gets_no_control_characters`
- `ui::output::tests::tabs_in_console_output_reach_the_next_tab_stop`
- `ui::tests::escapes_queued_with_the_exit_are_written_before_the_session_ends`
- `without_a_known_home_the_default_file_is_not_read`
- `without_a_known_home_the_project_state_is_neither_read_nor_saved`
- `working_directory_errors_from_the_file_name_file_line_and_key`
