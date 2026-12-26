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

## Widget and speech

- **Privacy, fixed d68c4faa.** BotSpeechService.kt:106, SpeechText.kt:7, 29.
  Listen to a reply containing https://example.com?token=private. With no
  slash after the domain the host capture included the query. Stop it at
  the query or fragment delimiter too.
- **Spoken code, fixed aee0f63f.** SpeechText.kt:3, 16–23 treated three
  tildes inside a four-tilde block as its end, reading code that followed.
  Require a bare closing fence at least as long as the opening fence.
- **Home Chat fails to open, left.** WorkModel.kt:596–616, 1226–1246, 1318,
  crates/mobile/src/ffi/watch.rs:539–560. Tap a widget reply on cold start.
  The initial work callback lists the bot before the Live callback. Both
  post to the main handler in that order. openWidgetBot returns while
  connecting and Live does not retry, leaving the tap pending until another
  work change. Drain the pending target when Live arrives too.
- **Background traffic, left.** BotWidgetConfigActivity.kt:136–166 and
  BotVoiceActivity.kt:150–174, 220–235, BotLink.kt:34–56, 77–84. Press Home
  with the bot chooser open or the voice sheet open after correction. The
  chooser keeps its display watch until disposal and the voice sheet holds
  its notification watch until destruction. Neither stops on Stop. Scope
  the chooser to STARTED and close and recreate the voice link when idle
  outside the foreground, allowing pending sends to settle.

## Session UI

- **False send confirmation, left.** SessionDetail.kt:684–691, 940.
  Send twice within 1.5 seconds. Starting the second send clears the note,
  cancelling the delay before justSent resets. If that send fails the
  spinner gives way to a persistent Sent check beside the error. Reset
  justSent on every note change or key it by note.
- **History dismissed on disconnect, left.** SessionDetail.kt:342–349,
  634, 789, WorkModel.kt:280–288, 1240. Open History with a fresh empty
  draft and drop the connection. Losing generation removes the prompt
  target and the entire Composer with its showHistory flag. Keep the
  picker alive by selection so its offline and reconnect paths can run.
- **Review lost on disconnect, left.** SessionDetail.kt:145–177,
  WorkModel.kt:1240. A temporary loss changes countSource to null. It
  resets changedFiles, removes Review and clamps the pager to Timeline.
  Keep the count by session and directory across transient connection
  changes until a definitive new result.
- **Home Chat hidden after selection, left.** Sessions.kt:281–292, 314–323,
  WorkModel.kt:1185–1201. Open Bots from the drawer on Issues and choose
  a bot. With no issue request and no Overview, the model selects its
  session but the view stays on Issues. Switch to Sessions on success for
  all Bot chooser origins.

## Whole files read

docs/spec/README.md, docs/spec/android.md, AndroidManifest.xml.

Age.kt, AgentLogin.kt, AgentLoginPolling.kt, App.kt, Backoff.kt, BotLink.kt, BotSpeechService.kt, BotVoiceActivity.kt, BotWidgetConfigActivity.kt, BotWidgetMarkdown.kt, BotWidgetModel.kt, BotWidgetProvider.kt, BotWidgetSpans.kt, BotWidgets.kt, ComposerImages.kt, ComposerPicker.kt, DefaultNetwork.kt, DetailPage.kt, Dictation.kt, DisplayConnection.kt, DraftFields.kt, Drafts.kt, Drawer.kt, ForegroundPolling.kt, ImagePicker.kt, IssuesModel.kt, KeptView.kt, LiveStatus.kt, MainActivity.kt, NotificationSettings.kt, NotificationTransitions.kt, OverviewTrail.kt, PickedFiles.kt, Preview.kt, PromptImages.kt, QueuedMessages.kt, ReviewPolling.kt, SessionDetail.kt, SessionIdentity.kt, SessionNotificationService.kt, SessionQuestionNotifications.kt, SessionRows.kt, SessionStatus.kt, SessionTree.kt, Sessions.kt, SpeechText.kt, Suggestions.kt, SwipeBack.kt, TextFieldSync.kt, TsumugiApplication.kt, VoiceDrafts.kt, VoiceInput.kt, VoiceTrigger.kt, WorkModel.kt
