# 5. macOS desktop notifications through osascript

- Status: Accepted
- Date: 2026-12-11

## Context

FleetPerch posts desktop notifications for alerts that need the user. On macOS the native API,
`UNUserNotificationCenter`, requires the calling process to be an app bundle that was granted
notification permission. FleetPerch ships as an unsigned (or ad-hoc signed) CLI binary. On
macOS 26 we checked the alternatives:

- An ad-hoc signed `FleetPerch.app` bundle in the data dir is **denied** notification permission
  by `UNUserNotificationCenter`.
- The older `NSUserNotification` trick of posting on behalf of another bundle identifier (bundle
  swizzling) is **silently dropped**: no error and no notification.
- Notifications under FleetPerch's own name and icon need a **Developer ID–signed** (and
  notarized) app bundle, which the project does not have yet.

## Decision

- On macOS, notifications are sent with `osascript -e 'display notification … with title …'`,
  spawned without waiting so the caller never blocks. Title and body are quoted as AppleScript
  string literals (quotes and backslashes escaped, control characters dropped), so agent text
  cannot inject script.
- On startup the daemon removes the `FleetPerch.app` that 0.2.1 development builds left in the
  data dir (unregistering it from Launch Services first), since it cannot deliver notifications.
- Linux uses D-Bus through `notify-rust` (falling back to `notify-send`), Windows uses native
  toasts; both run on their own thread, off the async runtime.

## Consequences

- Notifications work on a stock Mac with no signing, but macOS lists them under **Script
  Editor**: users must allow Script Editor in System Settings → Notifications, and clicking a
  notification opens Script Editor, not FleetPerch. The docs and the settings page say so.
- Revisit once FleetPerch ships a Developer ID–signed app (for example the planned Tauri app),
  and post as FleetPerch through `UNUserNotificationCenter`.
