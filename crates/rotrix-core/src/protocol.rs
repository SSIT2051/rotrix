//! RPC channel catalogue, generated from Motrix `src/shared/protocol/*.ts`.
//!
//! Channel names are the wire contract between the UI and the engine, so they
//! are copied verbatim. A channel that Rotrix does not implement yet is still
//! *known*: the server answers `notPorted` instead of `unknown channel`, which
//! lets the UI degrade instead of breaking.

pub mod command {
    pub const SAVE_NAS_SETTINGS: &str = "command:saveNasSettings";
    pub const ACKNOWLEDGE_GRAPHICS_RECOVERY_NOTICE: &str =
        "command:acknowledgeGraphicsRecoveryNotice";
    pub const EXECUTE_RENDERER_SUBMISSION: &str = "command:executeRendererSubmission";
    pub const ACKNOWLEDGE_RENDERER_INTENT: &str = "command:acknowledgeRendererIntent";
    pub const REPORT_RENDERER_SURFACE: &str = "command:reportRendererSurface";
    pub const ACKNOWLEDGE_RENDERER_PROBE: &str = "command:acknowledgeRendererProbe";
    pub const REPORT_RENDERER_FAILURE: &str = "command:reportRendererFailure";
    pub const RECOVER_CURRENT_RENDERER: &str = "command:recoverCurrentRenderer";
    pub const OPEN_RENDERER_DIAGNOSTICS: &str = "command:openRendererDiagnostics";
    pub const UPDATE_PLUGIN_OPERATION_DRAFT: &str = "command:updatePluginOperationDraft";
    pub const REVEAL_PLUGIN_OPERATION: &str = "command:revealPluginOperation";
    pub const GET_PLUGIN_OPERATIONS: &str = "command:getPluginOperations";
    pub const PREPARE_PLUGIN_OPERATION: &str = "command:preparePluginOperation";
    pub const PICK_PLUGIN_OPERATION_FILE: &str = "command:pickPluginOperationFile";
    pub const GET_PLUGIN_OPERATION_PICKER: &str = "command:getPluginOperationPicker";
    pub const DISCARD_PLUGIN_OPERATION: &str = "command:discardPluginOperation";
    pub const START_PLUGIN_OPERATION: &str = "command:startPluginOperation";
    pub const GET_PLUGIN_OPERATION_JOB: &str = "command:getPluginOperationJob";
    pub const CANCEL_PLUGIN_OPERATION: &str = "command:cancelPluginOperation";
    pub const PICK_FILE: &str = "command:pickFile";
    pub const ACTIVATE_LEGACY_BT: &str = "command:activateLegacyBt";
    pub const ACTIVATE_LEGACY_HTTP: &str = "command:activateLegacyHttp";
    pub const CANCEL_LEGACY_HTTP_ACTIVATION: &str = "command:cancelLegacyHttpActivation";
    pub const PICK_LEGACY_IMPORT_SOURCE: &str = "command:pickLegacyImportSource";
    pub const REVEAL_LEGACY_IMPORT_SOURCE: &str = "command:revealLegacyImportSource";
    pub const PICK_LEGACY_TORRENT_METADATA: &str = "command:pickLegacyTorrentMetadata";
    pub const COMMIT_LEGACY_IMPORT: &str = "command:commitLegacyImport";
    pub const RELEASE_LEGACY_IMPORT_PREVIEW: &str = "command:releaseLegacyImportPreview";
    pub const CANCEL_LEGACY_IMPORT: &str = "command:cancelLegacyImport";
    pub const RETRY_LEGACY_IMPORT: &str = "command:retryLegacyImport";
    pub const DISMISS_LEGACY_IMPORT_INVITATION: &str = "command:dismissLegacyImportInvitation";
    pub const FINISH_LEGACY_IMPORT_INVITATION: &str = "command:finishLegacyImportInvitation";
    pub const PREPARE_LEGACY_FRESH_DOWNLOAD: &str = "command:prepareLegacyFreshDownload";
    pub const EXPORT_LEGACY_IMPORT_REPORT: &str = "command:exportLegacyImportReport";
    pub const SET_COMPLETION_SHUTDOWN: &str = "command:setCompletionShutdown";
    pub const SAVE_DOWNLOADS_SETTINGS: &str = "command:saveDownloadsSettings";
    pub const PAUSE_TASK: &str = "command:pauseTask";
    pub const RESUME_TASK: &str = "command:resumeTask";
    pub const REMOVE_TASK: &str = "command:removeTask";
    pub const RE_ADD_TASK: &str = "command:reAddTask";
    pub const STOP_SEEDING_TASK: &str = "command:stopSeedingTask";
    pub const PAUSE_ALL_TASKS: &str = "command:pauseAllTasks";
    pub const RESUME_ALL_TASKS: &str = "command:resumeAllTasks";
    pub const CLEAR_STOPPED_TASKS: &str = "command:clearStoppedTasks";
    pub const PAUSE_TASKS: &str = "command:pauseTasks";
    pub const RESUME_TASKS: &str = "command:resumeTasks";
    pub const MOVE_TASKS: &str = "command:moveTasks";
    pub const CHANGE_BT_STORAGE: &str = "command:changeBtStorage";
    pub const CANCEL_BT_STORAGE: &str = "command:cancelBtStorage";
    pub const REMOVE_TASKS: &str = "command:removeTasks";
    pub const RE_ADD_TASKS: &str = "command:reAddTasks";
    pub const RETRY_TASKS: &str = "command:retryTasks";
    pub const STOP_SEEDING_TASKS: &str = "command:stopSeedingTasks";
    pub const SET_SELECTED_FILES: &str = "command:setSelectedFiles";
    pub const MUTATE_DIRECTORY_PREFERENCES: &str = "command:mutateDirectoryPreferences";
    pub const SAVE_GENERAL_SETTINGS: &str = "command:saveGeneralSettings";
    pub const UPDATE_SETTINGS: &str = "command:updateSettings";
    pub const OPEN_SETTINGS_DIRECTORY: &str = "command:openSettingsDirectory";
    pub const ACCEPT_DISCLAIMER: &str = "command:acceptDisclaimer";
    pub const DECLINE_DISCLAIMER: &str = "command:declineDisclaimer";
    pub const SET_DISCLAIMER_LANGUAGE: &str = "command:setDisclaimerLanguage";
    pub const ENABLE_PLUGIN: &str = "command:enablePlugin";
    pub const DISABLE_PLUGIN: &str = "command:disablePlugin";
    pub const UPDATE_PLUGIN_ORDER: &str = "command:updatePluginOrder";
    pub const UPDATE_PLUGIN_CONFIG: &str = "command:updatePluginConfig";
    pub const PREVIEW_BATCH_RENAME: &str = "command:previewBatchRename";
    pub const INSTALL_PLUGIN: &str = "command:installPlugin";
    pub const CONFIRM_PLUGIN_INSTALL: &str = "command:confirmPluginInstall";
    pub const CANCEL_PLUGIN_INSTALL: &str = "command:cancelPluginInstall";
    pub const UNINSTALL_PLUGIN: &str = "command:uninstallPlugin";
    pub const UPDATE_PLUGIN_GRANTS: &str = "command:updatePluginGrants";
    pub const CLEAR_PLUGIN_LOGS: &str = "command:clearPluginLogs";
    pub const SET_PLUGIN_LOG_VERBOSE: &str = "command:setPluginLogVerbose";
    pub const CHECK_PLUGIN_UPDATES: &str = "command:checkPluginUpdates";
    pub const INSTALL_BUILTIN_UPDATE: &str = "command:installBuiltinUpdate";
    pub const CONFIRM_BUILTIN_UPDATE: &str = "command:confirmBuiltinUpdate";
    pub const CANCEL_BUILTIN_UPDATE: &str = "command:cancelBuiltinUpdate";
    pub const REVERT_BUILTIN_TO_BUNDLED: &str = "command:revertBuiltinToBundled";
    pub const RESTART_ENGINE: &str = "command:restartEngine";
    pub const RECOVER_ENGINE: &str = "command:recoverEngine";
    pub const CONFIRM_PORT_SWITCH: &str = "command:confirmPortSwitch";
    pub const NEXT_TORRENT: &str = "command:nextTorrent";
    pub const DOWNLOAD_ALL_TORRENTS: &str = "command:downloadAllTorrents";
    pub const CLOSE_CURRENT_WINDOW: &str = "command:closeCurrentWindow";
    pub const MINIMIZE_CURRENT_WINDOW: &str = "command:minimizeCurrentWindow";
    pub const TOGGLE_MAXIMIZE_CURRENT_WINDOW: &str = "command:toggleMaximizeCurrentWindow";
    pub const SHOW_MAIN_WINDOW: &str = "command:showMainWindow";
    pub const SHOW_ADD_TASK_WINDOW: &str = "command:showAddTaskWindow";
    pub const PARSE_TORRENT: &str = "command:parseTorrent";
    pub const ADD_TORRENT_TASK: &str = "command:addTorrentTask";
    pub const ADD_MAGNET_TASK: &str = "command:addMagnetTask";
    pub const REOPEN_MAGNET_FILE_SELECTION: &str = "command:reopenMagnetFileSelection";
    pub const HANDLE_DROPPED_TORRENT: &str = "command:handleDroppedTorrent";
    pub const ENABLE_NAT: &str = "command:enableNat";
    pub const DISABLE_NAT: &str = "command:disableNat";
    pub const RUN_NAT_DIAGNOSTIC: &str = "command:runNatDiagnostic";
    pub const FORCE_REMAP_NAT: &str = "command:forceRemapNat";
    pub const EXPORT_NAT_BUNDLE: &str = "command:exportNatBundle";
    pub const CREATE_TORRENT: &str = "command:createTorrent";
    pub const PICK_TORRENT_SOURCE: &str = "command:pickTorrentSource";
    pub const SAVE_TORRENT_FILE: &str = "command:saveTorrentFile";
    pub const CHECK_FOR_UPDATES: &str = "command:checkForUpdates";
    pub const DOWNLOAD_UPDATE: &str = "command:downloadUpdate";
    pub const INSTALL_UPDATE: &str = "command:installUpdate";
    pub const APPLY_TASK_TRACKER_PLAN: &str = "command:applyTaskTrackerPlan";
    pub const SYNC_TRACKERS: &str = "command:syncTrackers";
    pub const RETRY_TRACKER_SOURCES: &str = "command:retryTrackerSources";
    pub const SYNC_TASK_BT_TRACKER: &str = "command:syncTaskBtTracker";
    pub const SET_TASK_BT_TRACKER: &str = "command:setTaskBtTracker";
    pub const PICK_SAVE_DIR: &str = "command:pickSaveDir";
    pub const CREATE_SERVER_DIRECTORY: &str = "command:createServerDirectory";
    pub const RESIZE_WINDOW: &str = "command:resizeWindow";
    pub const OPEN_EXTERNAL: &str = "command:openExternal";
    pub const REQUEST_DEFAULT_TORRENT_HANDLER: &str = "command:requestDefaultTorrentHandler";
    pub const ENABLE_APP_IMAGE_INTEGRATION: &str = "command:enableAppImageIntegration";
    pub const CONFIGURE_APP_IMAGE_NATIVE_HOST: &str = "command:configureAppImageNativeHost";
    pub const REMOVE_APP_IMAGE_INTEGRATION: &str = "command:removeAppImageIntegration";
    pub const REVEAL_IN_FOLDER: &str = "command:revealInFolder";
    pub const OPEN_TASK_FILE: &str = "command:openTaskFile";
    pub const UPDATE_MENU_CONTEXT: &str = "command:updateMenuContext";
    pub const EXECUTE_APPLICATION_MENU_ITEM: &str = "command:executeApplicationMenuItem";
    pub const CREATE_TASK: &str = "command:createTask";
    pub const MEDIA_PREVIEW: &str = "command:mediaPreview";
    pub const MEDIA_SELECTION: &str = "command:mediaSelection";
    pub const UPDATE_GEO_I_P_DATABASE: &str = "command:updateGeoIPDatabase";
    pub const MARK_NOTIFICATION_READ: &str = "command:markNotificationRead";
    pub const MARK_ALL_NOTIFICATIONS_READ: &str = "command:markAllNotificationsRead";
    pub const DELETE_NOTIFICATION: &str = "command:deleteNotification";
    pub const CLEAR_NOTIFICATIONS: &str = "command:clearNotifications";
    pub const INSTALL_CLI_TOOL: &str = "command:installCliTool";
    pub const INSTALL_YTDLP: &str = "command:installYtdlp";
    pub const CANCEL_YTDLP_INSTALL: &str = "command:cancelYtdlpInstall";
    pub const INSTALL_FFMPEG: &str = "command:installFfmpeg";
    pub const CANCEL_FFMPEG_INSTALL: &str = "command:cancelFfmpegInstall";
}

pub mod query {
    pub const GET_NAS_SETTINGS: &str = "query:getNasSettings";
    pub const GET_PORTABLE_MODE: &str = "query:getPortableMode";
    pub const GET_GRAPHICS_RECOVERY_NOTICE: &str = "query:getGraphicsRecoveryNotice";
    pub const GET_RENDERER_SESSION: &str = "query:getRendererSession";
    pub const GET_LEGACY_IMPORT_NAVIGATION: &str = "query:getLegacyImportNavigation";
    pub const GET_LEGACY_BT_ACTIVATION_AVAILABILITY: &str =
        "query:getLegacyBtActivationAvailability";
    pub const GET_LEGACY_HTTP_ACTIVATION_AVAILABILITY: &str =
        "query:getLegacyHttpActivationAvailability";
    pub const DISCOVER_LEGACY_IMPORT: &str = "query:discoverLegacyImport";
    pub const SCAN_LEGACY_IMPORT: &str = "query:scanLegacyImport";
    pub const GET_LEGACY_IMPORT_RUN: &str = "query:getLegacyImportRun";
    pub const GET_COMPLETION_SHUTDOWN: &str = "query:getCompletionShutdown";
    pub const GET_DOWNLOADS_SETTINGS_DRAFT: &str = "query:getDownloadsSettingsDraft";
    pub const GET_DISCLAIMER_STATE: &str = "query:getDisclaimerState";
    pub const LIST_TASKS: &str = "query:listTasks";
    pub const GET_TASK_DETAIL: &str = "query:getTaskDetail";
    pub const GET_TASK_HTTP_RETRY_AVAILABILITY: &str = "query:getTaskHttpRetryAvailability";
    pub const GET_STATS: &str = "query:getStats";
    pub const GET_TASK_SPEED_HISTORY: &str = "query:getTaskSpeedHistory";
    pub const GET_TASK_INSPECTOR_ACTIVITY: &str = "query:getTaskInspectorActivity";
    pub const GET_GENERAL_SETTINGS_DRAFT: &str = "query:getGeneralSettingsDraft";
    pub const GET_DIRECTORY_PREFERENCES: &str = "query:getDirectoryPreferences";
    pub const LIST_SERVER_DIRECTORY_LOCATIONS: &str = "query:listServerDirectoryLocations";
    pub const GET_SETTINGS: &str = "query:getSettings";
    pub const GET_SETTINGS_FILE_LOCATION: &str = "query:getSettingsFileLocation";
    pub const GET_SYSTEM_ACCENT_COLOR: &str = "query:getSystemAccentColor";
    pub const GET_UPDATE_STATE: &str = "query:getUpdateState";
    pub const GET_SYSTEM_PROXY: &str = "query:getSystemProxy";
    pub const LIST_PLUGINS: &str = "query:listPlugins";
    pub const GET_PLUGIN_MANIFEST: &str = "query:getPluginManifest";
    pub const GET_PLUGIN_CONFIG: &str = "query:getPluginConfig";
    pub const GET_PLUGIN_GRANTS: &str = "query:getPluginGrants";
    pub const LIST_PLUGIN_GRANTS: &str = "query:listPluginGrants";
    pub const GET_PLUGIN_COMMAND_GRAPH: &str = "query:getPluginCommandGraph";
    pub const GET_PLUGIN_LOGS: &str = "query:getPluginLogs";
    pub const GET_PLUGIN_LOG_STATE: &str = "query:getPluginLogState";
    pub const LIST_REGISTRY_PLUGINS: &str = "query:listRegistryPlugins";
    pub const GET_REGISTRY_STATUS: &str = "query:getRegistryStatus";
    pub const GET_REGISTRY_PLUGIN: &str = "query:getRegistryPlugin";
    pub const GET_CONTRIBUTION_INDEX: &str = "query:getContributionIndex";
    pub const CHECK_PLUGIN_COMPATIBILITY: &str = "query:checkPluginCompatibility";
    pub const GET_PLUGIN_HOOK_RANK: &str = "query:getPluginHookRank";
    pub const GET_TASK_FILES: &str = "query:getTaskFiles";
    pub const GET_TASK_PIECES: &str = "query:getTaskPieces";
    pub const GET_TASK_PEERS: &str = "query:getTaskPeers";
    pub const GET_ENGINE_TASK_OPTIONS: &str = "query:getEngineTaskOptions";
    pub const GET_ENGINE_STATUS: &str = "query:getEngineStatus";
    pub const GET_ENGINE_DIAGNOSTICS: &str = "query:getEngineDiagnostics";
    pub const GET_NAT_STATUS: &str = "query:getNatStatus";
    pub const GET_NAT_DIAGNOSTIC: &str = "query:getNatDiagnostic";
    pub const GET_TUNING_RECOMMENDATION: &str = "query:getTuningRecommendation";
    pub const GET_TASK_TRACKER_PLAN: &str = "query:getTaskTrackerPlan";
    pub const GET_TRACKER_LIST: &str = "query:getTrackerList";
    pub const GET_TRACKER_SYNC_STATUS: &str = "query:getTrackerSyncStatus";
    pub const GET_TRACKER_SOURCES: &str = "query:getTrackerSources";
    pub const GET_TASK_BT_TRACKER: &str = "query:getTaskBtTracker";
    pub const LIST_ALLOWED_SAVE_DIRS: &str = "query:listAllowedSaveDirs";
    pub const LIST_SERVER_DIRECTORIES: &str = "query:listServerDirectories";
    pub const VALIDATE_SERVER_FILE: &str = "query:validateServerFile";
    pub const VALIDATE_SERVER_DIRECTORY: &str = "query:validateServerDirectory";
    pub const GET_GEO_I_P_STATUS: &str = "query:getGeoIPStatus";
    pub const GET_FFMPEG_DETECTION: &str = "query:getFfmpegDetection";
    pub const GET_YTDLP_DETECTION: &str = "query:getYtdlpDetection";
    pub const GET_YTDLP_INSTALL_STATUS: &str = "query:getYtdlpInstallStatus";
    pub const GET_FFMPEG_INSTALL_STATUS: &str = "query:getFfmpegInstallStatus";
    pub const GET_SPEED_HISTORY: &str = "query:getSpeedHistory";
    pub const GET_TRANSFER_STATS: &str = "query:getTransferStats";
    pub const GET_TASK_ACTIVITY: &str = "query:getTaskActivity";
    pub const GET_SPEED_LIMIT_STATE: &str = "query:getSpeedLimitState";
    pub const LIST_NOTIFICATIONS: &str = "query:listNotifications";
    pub const GET_UNREAD_NOTIFICATION_COUNT: &str = "query:getUnreadNotificationCount";
    pub const GET_CLI_TOOL_STATUS: &str = "query:getCliToolStatus";
    pub const GET_APP_IMAGE_INTEGRATION_STATUS: &str = "query:getAppImageIntegrationStatus";
    pub const GET_APP_IMAGE_NATIVE_HOST_STATUS: &str = "query:getAppImageNativeHostStatus";
    pub const GET_LINUX_DEFAULT_ASSOCIATIONS: &str = "query:getLinuxDefaultAssociations";
    pub const GET_WINDOWS_DEFAULT_ASSOCIATIONS: &str = "query:getWindowsDefaultAssociations";
    pub const GET_APPLICATION_MENU: &str = "query:getApplicationMenu";
    pub const CHECK_TASK_FILE_EXISTS: &str = "query:checkTaskFileExists";
}

pub mod event {
    pub const RENDERER_INTENT: &str = "event:rendererIntent";
    pub const RENDERER_HEALTH_PROBE: &str = "event:rendererHealthProbe";
    pub const LEGACY_IMPORT_NAVIGATION_CHANGED: &str = "event:legacyImportNavigationChanged";
    pub const COMPLETION_SHUTDOWN_CHANGED: &str = "event:completionShutdownChanged";
    pub const MEDIA_TOOLS_CHANGED: &str = "event:mediaToolsChanged";
    pub const MEDIA_SELECTION_CHANGED: &str = "event:mediaSelectionChanged";
    pub const TASK_UPDATED: &str = "event:taskUpdated";
    pub const TASK_FILES_UPDATED: &str = "event:taskFilesUpdated";
    pub const BT_STORAGE_PROGRESS: &str = "event:btStorageProgress";
    pub const TASK_ACTIVITY_UPDATED: &str = "event:taskActivityUpdated";
    pub const TASK_INSPECTOR_ACTIVITY_UPDATED: &str = "event:taskInspectorActivityUpdated";
    pub const STATS_UPDATED: &str = "event:statsUpdated";
    pub const ENGINE_DISCONNECTED: &str = "event:engineDisconnected";
    pub const ENGINE_RECOVERED: &str = "event:engineRecovered";
    pub const ENGINE_RECONNECTING: &str = "event:engineReconnecting";
    pub const PLUGIN_ERROR: &str = "event:pluginError";
    pub const PLUGIN_TIMEOUT: &str = "event:pluginTimeout";
    pub const PLUGIN_STATUS_CHANGED: &str = "event:pluginStatusChanged";
    pub const PLUGIN_SECURITY_CHANGED: &str = "event:pluginSecurityChanged";
    pub const PLUGIN_INSTALLED: &str = "event:pluginInstalled";
    pub const PLUGIN_UNINSTALLED: &str = "event:pluginUninstalled";
    pub const PLUGIN_INSTALL_CONSENT_REQUESTED: &str = "event:pluginInstallConsentRequested";
    pub const PLUGIN_INSTALL_PROGRESS: &str = "event:pluginInstallProgress";
    pub const ENGINE_STATE_CHANGED: &str = "event:engineStateChanged";
    pub const ENGINE_ACTIVE_CHANGED: &str = "event:engineActiveChanged";
    pub const ENGINE_RESTART_REQUIRED: &str = "event:engineRestartRequired";
    pub const PORT_CONFLICT: &str = "event:portConflict";
    pub const PROTOCOL_URL: &str = "event:protocolUrl";
    pub const PROTOCOL_TORRENT_FILE: &str = "event:protocolTorrentFile";
    pub const TORRENT_QUEUE_SIZE_CHANGED: &str = "event:torrentQueueSizeChanged";
    pub const APP_CRASH: &str = "event:appCrash";
    pub const APP_ERROR: &str = "event:appError";
    pub const DIRECTORY_PREFERENCES_CHANGED: &str = "event:directoryPreferencesChanged";
    pub const SETTINGS_CHANGED: &str = "event:settingsChanged";
    pub const REDUCED_MOTION_CHANGED: &str = "event:reducedMotionChanged";
    pub const LIQUID_GLASS_CHANGED: &str = "event:liquidGlassChanged";
    pub const SIDEBAR_COLOR_CHANGED: &str = "event:sidebarColorChanged";
    pub const DOWNLOADS_OPENING_VIEW_CHANGED: &str = "event:downloadsOpeningViewChanged";
    pub const STATS_BAR_VISIBILITY_CHANGED: &str = "event:statsBarVisibilityChanged";
    pub const SYSTEM_ACCENT_COLOR_CHANGED: &str = "event:systemAccentColorChanged";
    pub const BYTE_UNIT_SYSTEM_CHANGED: &str = "event:byteUnitSystemChanged";
    pub const LOCALE_CHANGED: &str = "event:localeChanged";
    pub const SPEED_LIMIT_CHANGED: &str = "event:speedLimitChanged";
    pub const MAGNET_FILE_SELECTION: &str = "event:magnetFileSelection";
    pub const MAGNET_FILE_SELECTION_SETTLED: &str = "event:magnetFileSelectionSettled";
    pub const SET_ADD_TASK_MODE: &str = "event:setAddTaskMode";
    pub const NAT_STATE_CHANGED: &str = "event:natStateChanged";
    pub const NAT_MAPPING_UPDATED: &str = "event:natMappingUpdated";
    pub const NAT_DIAGNOSTIC_COMPLETED: &str = "event:natDiagnosticCompleted";
    pub const NAT_GATEWAY_CHANGED: &str = "event:natGatewayChanged";
    pub const NAT_ERROR: &str = "event:natError";
    pub const TUNING_UPDATED: &str = "event:tuningUpdated";
    pub const TRACKER_LIST_UPDATED: &str = "event:trackerListUpdated";
    pub const TRACKER_SYNC_STATUS_CHANGED: &str = "event:trackerSyncStatusChanged";
    pub const TRACKER_SYNC_FAILED: &str = "event:trackerSyncFailed";
    pub const NAVIGATE_TO: &str = "event:navigateTo";
    pub const TOAST_SHOW: &str = "event:toastShow";
    pub const UPDATE_STATE_CHANGED: &str = "event:updateStateChanged";
    pub const UPDATE_CHECK_STARTED: &str = "event:updateCheckStarted";
    pub const UPDATE_AVAILABLE: &str = "event:updateAvailable";
    pub const UPDATE_NOT_AVAILABLE: &str = "event:updateNotAvailable";
    pub const UPDATE_DOWNLOAD_PROGRESS: &str = "event:updateDownloadProgress";
    pub const UPDATE_DOWNLOADED: &str = "event:updateDownloaded";
    pub const UPDATE_CANCELLED: &str = "event:updateCancelled";
    pub const UPDATE_ERROR: &str = "event:updateError";
    pub const GEO_I_P_UPDATE_PROGRESS: &str = "event:geoipUpdateProgress";
    pub const GEO_I_P_STATUS_CHANGED: &str = "event:geoipStatusChanged";
    pub const YTDLP_INSTALL_STATUS_CHANGED: &str = "event:ytdlpInstallStatusChanged";
    pub const FFMPEG_INSTALL_STATUS_CHANGED: &str = "event:ffmpegInstallStatusChanged";
    pub const PLUGIN_CONFIG_CHANGED: &str = "event:pluginConfigChanged";
    pub const PLUGIN_GRANTS_CHANGED: &str = "event:pluginGrantsChanged";
    pub const PLUGIN_EVICTED: &str = "event:pluginEvicted";
    pub const PLUGIN_ACTIVATION_CAP_EXCEEDED: &str = "event:pluginActivationCapExceeded";
    pub const PLUGIN_LOG: &str = "event:pluginLog";
    pub const CONTRIBUTION_INDEX_CHANGED: &str = "event:contributionIndexChanged";
    pub const PLUGIN_COMMAND_INVOKED: &str = "event:pluginCommandInvoked";
    pub const NOTIFICATION_ADDED: &str = "event:notificationAdded";
    pub const NOTIFICATIONS_CHANGED: &str = "event:notificationsChanged";
    pub const ENGINE_FAILURE_OCCURRED: &str = "event:engineFailureOccurred";
    pub const ENGINE_COMPATIBILITY_WARNING: &str = "event:engineCompatibilityWarning";
    pub const CREATE_TORRENT_PROGRESS: &str = "event:createTorrentProgress";
    pub const RENDERER_TASK_MENU_REQUESTED: &str = "event:rendererTaskMenuRequested";
    pub const APPLICATION_MENU_CHANGED: &str = "event:applicationMenuChanged";
    pub const TASK_SELECT_ALL: &str = "event:taskSelectAll";
    pub const WINDOW_MAXIMIZED_CHANGED: &str = "event:windowMaximizedChanged";
}

pub const COMMANDS: [&str; 134] = [
    "command:saveNasSettings",
    "command:acknowledgeGraphicsRecoveryNotice",
    "command:executeRendererSubmission",
    "command:acknowledgeRendererIntent",
    "command:reportRendererSurface",
    "command:acknowledgeRendererProbe",
    "command:reportRendererFailure",
    "command:recoverCurrentRenderer",
    "command:openRendererDiagnostics",
    "command:updatePluginOperationDraft",
    "command:revealPluginOperation",
    "command:getPluginOperations",
    "command:preparePluginOperation",
    "command:pickPluginOperationFile",
    "command:getPluginOperationPicker",
    "command:discardPluginOperation",
    "command:startPluginOperation",
    "command:getPluginOperationJob",
    "command:cancelPluginOperation",
    "command:pickFile",
    "command:activateLegacyBt",
    "command:activateLegacyHttp",
    "command:cancelLegacyHttpActivation",
    "command:pickLegacyImportSource",
    "command:revealLegacyImportSource",
    "command:pickLegacyTorrentMetadata",
    "command:commitLegacyImport",
    "command:releaseLegacyImportPreview",
    "command:cancelLegacyImport",
    "command:retryLegacyImport",
    "command:dismissLegacyImportInvitation",
    "command:finishLegacyImportInvitation",
    "command:prepareLegacyFreshDownload",
    "command:exportLegacyImportReport",
    "command:setCompletionShutdown",
    "command:saveDownloadsSettings",
    "command:pauseTask",
    "command:resumeTask",
    "command:removeTask",
    "command:reAddTask",
    "command:stopSeedingTask",
    "command:pauseAllTasks",
    "command:resumeAllTasks",
    "command:clearStoppedTasks",
    "command:pauseTasks",
    "command:resumeTasks",
    "command:moveTasks",
    "command:changeBtStorage",
    "command:cancelBtStorage",
    "command:removeTasks",
    "command:reAddTasks",
    "command:retryTasks",
    "command:stopSeedingTasks",
    "command:setSelectedFiles",
    "command:mutateDirectoryPreferences",
    "command:saveGeneralSettings",
    "command:updateSettings",
    "command:openSettingsDirectory",
    "command:acceptDisclaimer",
    "command:declineDisclaimer",
    "command:setDisclaimerLanguage",
    "command:enablePlugin",
    "command:disablePlugin",
    "command:updatePluginOrder",
    "command:updatePluginConfig",
    "command:previewBatchRename",
    "command:installPlugin",
    "command:confirmPluginInstall",
    "command:cancelPluginInstall",
    "command:uninstallPlugin",
    "command:updatePluginGrants",
    "command:clearPluginLogs",
    "command:setPluginLogVerbose",
    "command:checkPluginUpdates",
    "command:installBuiltinUpdate",
    "command:confirmBuiltinUpdate",
    "command:cancelBuiltinUpdate",
    "command:revertBuiltinToBundled",
    "command:restartEngine",
    "command:recoverEngine",
    "command:confirmPortSwitch",
    "command:nextTorrent",
    "command:downloadAllTorrents",
    "command:closeCurrentWindow",
    "command:minimizeCurrentWindow",
    "command:toggleMaximizeCurrentWindow",
    "command:showMainWindow",
    "command:showAddTaskWindow",
    "command:parseTorrent",
    "command:addTorrentTask",
    "command:addMagnetTask",
    "command:reopenMagnetFileSelection",
    "command:handleDroppedTorrent",
    "command:enableNat",
    "command:disableNat",
    "command:runNatDiagnostic",
    "command:forceRemapNat",
    "command:exportNatBundle",
    "command:createTorrent",
    "command:pickTorrentSource",
    "command:saveTorrentFile",
    "command:checkForUpdates",
    "command:downloadUpdate",
    "command:installUpdate",
    "command:applyTaskTrackerPlan",
    "command:syncTrackers",
    "command:retryTrackerSources",
    "command:syncTaskBtTracker",
    "command:setTaskBtTracker",
    "command:pickSaveDir",
    "command:createServerDirectory",
    "command:resizeWindow",
    "command:openExternal",
    "command:requestDefaultTorrentHandler",
    "command:enableAppImageIntegration",
    "command:configureAppImageNativeHost",
    "command:removeAppImageIntegration",
    "command:revealInFolder",
    "command:openTaskFile",
    "command:updateMenuContext",
    "command:executeApplicationMenuItem",
    "command:createTask",
    "command:mediaPreview",
    "command:mediaSelection",
    "command:updateGeoIPDatabase",
    "command:markNotificationRead",
    "command:markAllNotificationsRead",
    "command:deleteNotification",
    "command:clearNotifications",
    "command:installCliTool",
    "command:installYtdlp",
    "command:cancelYtdlpInstall",
    "command:installFfmpeg",
    "command:cancelFfmpegInstall",
];

pub const QUERIES: [&str; 77] = [
    "query:getNasSettings",
    "query:getPortableMode",
    "query:getGraphicsRecoveryNotice",
    "query:getRendererSession",
    "query:getLegacyImportNavigation",
    "query:getLegacyBtActivationAvailability",
    "query:getLegacyHttpActivationAvailability",
    "query:discoverLegacyImport",
    "query:scanLegacyImport",
    "query:getLegacyImportRun",
    "query:getCompletionShutdown",
    "query:getDownloadsSettingsDraft",
    "query:getDisclaimerState",
    "query:listTasks",
    "query:getTaskDetail",
    "query:getTaskHttpRetryAvailability",
    "query:getStats",
    "query:getTaskSpeedHistory",
    "query:getTaskInspectorActivity",
    "query:getGeneralSettingsDraft",
    "query:getDirectoryPreferences",
    "query:listServerDirectoryLocations",
    "query:getSettings",
    "query:getSettingsFileLocation",
    "query:getSystemAccentColor",
    "query:getUpdateState",
    "query:getSystemProxy",
    "query:listPlugins",
    "query:getPluginManifest",
    "query:getPluginConfig",
    "query:getPluginGrants",
    "query:listPluginGrants",
    "query:getPluginCommandGraph",
    "query:getPluginLogs",
    "query:getPluginLogState",
    "query:listRegistryPlugins",
    "query:getRegistryStatus",
    "query:getRegistryPlugin",
    "query:getContributionIndex",
    "query:checkPluginCompatibility",
    "query:getPluginHookRank",
    "query:getTaskFiles",
    "query:getTaskPieces",
    "query:getTaskPeers",
    "query:getEngineTaskOptions",
    "query:getEngineStatus",
    "query:getEngineDiagnostics",
    "query:getNatStatus",
    "query:getNatDiagnostic",
    "query:getTuningRecommendation",
    "query:getTaskTrackerPlan",
    "query:getTrackerList",
    "query:getTrackerSyncStatus",
    "query:getTrackerSources",
    "query:getTaskBtTracker",
    "query:listAllowedSaveDirs",
    "query:listServerDirectories",
    "query:validateServerFile",
    "query:validateServerDirectory",
    "query:getGeoIPStatus",
    "query:getFfmpegDetection",
    "query:getYtdlpDetection",
    "query:getYtdlpInstallStatus",
    "query:getFfmpegInstallStatus",
    "query:getSpeedHistory",
    "query:getTransferStats",
    "query:getTaskActivity",
    "query:getSpeedLimitState",
    "query:listNotifications",
    "query:getUnreadNotificationCount",
    "query:getCliToolStatus",
    "query:getAppImageIntegrationStatus",
    "query:getAppImageNativeHostStatus",
    "query:getLinuxDefaultAssociations",
    "query:getWindowsDefaultAssociations",
    "query:getApplicationMenu",
    "query:checkTaskFileExists",
];

pub const EVENTS: [&str; 85] = [
    "event:rendererIntent",
    "event:rendererHealthProbe",
    "event:legacyImportNavigationChanged",
    "event:completionShutdownChanged",
    "event:mediaToolsChanged",
    "event:mediaSelectionChanged",
    "event:taskUpdated",
    "event:taskFilesUpdated",
    "event:btStorageProgress",
    "event:taskActivityUpdated",
    "event:taskInspectorActivityUpdated",
    "event:statsUpdated",
    "event:engineDisconnected",
    "event:engineRecovered",
    "event:engineReconnecting",
    "event:pluginError",
    "event:pluginTimeout",
    "event:pluginStatusChanged",
    "event:pluginSecurityChanged",
    "event:pluginInstalled",
    "event:pluginUninstalled",
    "event:pluginInstallConsentRequested",
    "event:pluginInstallProgress",
    "event:engineStateChanged",
    "event:engineActiveChanged",
    "event:engineRestartRequired",
    "event:portConflict",
    "event:protocolUrl",
    "event:protocolTorrentFile",
    "event:torrentQueueSizeChanged",
    "event:appCrash",
    "event:appError",
    "event:directoryPreferencesChanged",
    "event:settingsChanged",
    "event:reducedMotionChanged",
    "event:liquidGlassChanged",
    "event:sidebarColorChanged",
    "event:downloadsOpeningViewChanged",
    "event:statsBarVisibilityChanged",
    "event:systemAccentColorChanged",
    "event:byteUnitSystemChanged",
    "event:localeChanged",
    "event:speedLimitChanged",
    "event:magnetFileSelection",
    "event:magnetFileSelectionSettled",
    "event:setAddTaskMode",
    "event:natStateChanged",
    "event:natMappingUpdated",
    "event:natDiagnosticCompleted",
    "event:natGatewayChanged",
    "event:natError",
    "event:tuningUpdated",
    "event:trackerListUpdated",
    "event:trackerSyncStatusChanged",
    "event:trackerSyncFailed",
    "event:navigateTo",
    "event:toastShow",
    "event:updateStateChanged",
    "event:updateCheckStarted",
    "event:updateAvailable",
    "event:updateNotAvailable",
    "event:updateDownloadProgress",
    "event:updateDownloaded",
    "event:updateCancelled",
    "event:updateError",
    "event:geoipUpdateProgress",
    "event:geoipStatusChanged",
    "event:ytdlpInstallStatusChanged",
    "event:ffmpegInstallStatusChanged",
    "event:pluginConfigChanged",
    "event:pluginGrantsChanged",
    "event:pluginEvicted",
    "event:pluginActivationCapExceeded",
    "event:pluginLog",
    "event:contributionIndexChanged",
    "event:pluginCommandInvoked",
    "event:notificationAdded",
    "event:notificationsChanged",
    "event:engineFailureOccurred",
    "event:engineCompatibilityWarning",
    "event:createTorrentProgress",
    "event:rendererTaskMenuRequested",
    "event:applicationMenuChanged",
    "event:taskSelectAll",
    "event:windowMaximizedChanged",
];

pub fn is_known_command(channel: &str) -> bool {
    COMMANDS.contains(&channel)
}

pub fn is_known_query(channel: &str) -> bool {
    QUERIES.contains(&channel)
}

/// Envelope used by every RPC response, matching `src/shared/protocol/errors.ts`.
pub fn rpc_success<T: serde::Serialize>(value: T) -> serde_json::Value {
    serde_json::json!({ "ok": true, "value": value })
}

pub fn rpc_failure(code: &str, message: Option<&str>) -> serde_json::Value {
    let mut error = serde_json::json!({ "code": code });
    if let Some(message) = message {
        error["message"] = serde_json::Value::String(message.to_string());
    }
    serde_json::json!({ "ok": false, "error": error })
}
