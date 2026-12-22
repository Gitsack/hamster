-- Only aggregate configuration facts. Never send endpoints, credentials or message contents.
SELECT jsonb_build_object(
    'folders', (SELECT count(*) FROM root_folders),
    'profiles', (SELECT count(*) FROM quality_profiles),
    'formats', (SELECT count(*) FROM custom_formats),
    'lists', (SELECT count(*) FROM import_lists WHERE enabled),
    'indexers', (SELECT count(*) FROM indexers WHERE type = 'newznab' AND enabled AND supports_search),
    'prowlarr', EXISTS(SELECT FROM prowlarr_configs WHERE sync_enabled),
    'clients', (SELECT count(*) FROM download_clients WHERE enabled),
    'users', (SELECT count(*) FROM users),
    'admins', (SELECT count(*) FROM users WHERE is_admin),
    'targets', (SELECT count(*) FROM webhooks WHERE enabled)
        + (SELECT count(*) FROM notification_providers WHERE enabled)
        + (SELECT count(*) FROM media_server_configs WHERE enabled),
    'failedHooks', (SELECT count(*) FROM webhook_history WHERE NOT success AND created_at >= now() - interval '24 hours'),
    'failedNotifications', (SELECT count(*) FROM notification_history WHERE NOT success AND created_at >= now() - interval '24 hours')
)
