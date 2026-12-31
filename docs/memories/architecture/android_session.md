# Android session: WebDAV creds only

- No vault/passphrase on Android: a session is the WebDAV login. `KeystoreCredStore` (`android/data/.../session/`) encrypts "user\npass" with the AndroidKeyStore key alias `waystone_session` into `filesDir/session/creds.bin`; the app sees it through `SessionCredStore` (`vm/Seams.kt`).
- Login check = `dav.propfind("/")` (a 401 throws `WaystoneException.WebDav`): `SetupEngine.run` before storing creds, `UnlockEngine` (the "Sign in" screen, route still `UNLOCK`) on auto sign-in and on submit. Rejected stored creds are cleared and the password form shown.
- The Android Gradle build cannot run on the dev VM (no SDK/JDK): Kotlin is verified only by the CI job `android`. After a UniFFI signature change, regenerate `mobile/bindings` with `mobile/generate-bindings.sh` (`mobile/tests/kotlin_up_to_date.rs` fails otherwise).
