export interface AppConfig {
  device_id: string;
  device_name: string;
  notifications_enabled: boolean;
  paused: boolean;
  backend: {
    ntfy: { host: string; topic: string };
    max_attachment_size_mb: number;
  };
  crypto: { enabled: boolean };
  log_level: string;
  // Runtime-injected by get_config — not stored in TOML
  launch_at_login: boolean;
  has_ntfy_token: boolean;
  has_passphrase: boolean;
}
