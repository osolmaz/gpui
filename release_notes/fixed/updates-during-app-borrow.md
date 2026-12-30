gpui: Stop `on_drop` guards and platform callbacks, such as lifecycle events,
memory warnings, menu actions and notification responses, from panicking when
they run during an app update, and stop window changes such as resizes and
activation from being lost. They are now handled after the update, and are
skipped if the app is quitting or was released.
