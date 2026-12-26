# Android fault hunt

Locations are relative to android/app/src/main/kotlin/io/github/aikawa9376/tsumugi/android
unless stated otherwise. Base 15cf159d. Static review only, with no builds or test runs.

## Lifecycle

- **Lost work, left.** WorkModel.kt:291–300, DraftFields.kt:19, ImagePicker.kt:33–71,
  WorkModel.kt:1618–1643, IssuesModel.kt:165–167. Write an issue with pictures,
  open the camera, then let Android reclaim the background process. The activity
  restores the picker target, but the fresh model has no draft for the key.
  The result fails canAttach and the app deletes even the new capture. Prompt
  words and previous attachments also live only in the model. Rotation alone
  retains that model. Restore the draft and selection before accepting results,
  with private files for bytes and saved keys for the pending operation. Keep
  in-flight sends unconfirmed after process loss.
- **Sign-in stuck, left.** WorkModel.kt:1226–1244, 1273–1278, 1365–1403,
  App.kt:96, AgentLogin.kt:82. Lose the gateway during Start or Submit while
  the Android network stays up. The same watch reports non-live, clearing
  generation but leaving inFlight set. The old answer is discarded. Reconnecting
  to the same work host preserves the pending attempt, so every poll skips
  Read and the controls stay disabled. Pause pending attempts on loss of live
  standing as disconnectDisplay already does at WorkModel.kt:429.
- **UI thread I/O, left.** WorkModel.kt:342, 1232, 2168–2210,
  crates/mobile/src/ffi.rs:407, crates/mobile/src/machines.rs:96–104, 180–189.
  Connecting calls phone.machines on the main handler, taking a lock and
  reading and parsing machines.json. Editing a machine synchronously rewrites
  and rereads that file per field. Move these calls to a serialized IO
  dispatcher and publish only results for the current watch or edit.

## Whole files read

docs/spec/README.md, docs/spec/android.md, AndroidManifest.xml.

AgentLogin.kt, AgentLoginPolling.kt, App.kt, Backoff.kt, ComposerImages.kt, DefaultNetwork.kt, DisplayConnection.kt, DraftFields.kt, Drafts.kt, ForegroundPolling.kt, ImagePicker.kt, IssuesModel.kt, KeptView.kt, MainActivity.kt, PickedFiles.kt, PromptImages.kt, TextFieldSync.kt, TsumugiApplication.kt, VoiceDrafts.kt, WorkModel.kt
