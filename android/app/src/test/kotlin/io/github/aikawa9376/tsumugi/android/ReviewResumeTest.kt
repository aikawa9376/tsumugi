package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.ReviewCommentHistory
import io.github.aikawa9376.tsumugi.core.ReviewConfirmOutcome
import io.github.aikawa9376.tsumugi.core.ReviewGoneReason
import io.github.aikawa9376.tsumugi.core.ReviewGuideMention
import io.github.aikawa9376.tsumugi.core.ReviewHistoryOutcome
import io.github.aikawa9376.tsumugi.core.ReviewHunk
import io.github.aikawa9376.tsumugi.core.ReviewItem
import io.github.aikawa9376.tsumugi.core.ReviewMoveOutcome
import io.github.aikawa9376.tsumugi.core.ReviewNavigation
import io.github.aikawa9376.tsumugi.core.ReviewPatch
import io.github.aikawa9376.tsumugi.core.ReviewPlace
import io.github.aikawa9376.tsumugi.core.ReviewResumeOutcome
import io.github.aikawa9376.tsumugi.core.ReviewResumeState
import io.github.aikawa9376.tsumugi.core.ReviewSection
import io.github.aikawa9376.tsumugi.core.ReviewSectionKind
import io.github.aikawa9376.tsumugi.core.ReviewSectionRef
import io.github.aikawa9376.tsumugi.core.ReviewSide
import io.github.aikawa9376.tsumugi.core.ReviewSinceChange
import io.github.aikawa9376.tsumugi.core.ReviewSinceFile
import io.github.aikawa9376.tsumugi.core.ReviewSinceOutcome
import io.github.aikawa9376.tsumugi.core.ReviewSinceView
import io.github.aikawa9376.tsumugi.core.ReviewSpot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ReviewResumeTest {
    private val sections = orderedGuideSections(
        listOf(
            section("Tests", ReviewSectionKind.TEST, "t.rs"),
            section("Core", ReviewSectionKind.CORE, "a.rs", "b.rs"),
            section("Glue", ReviewSectionKind.GLUE, "g.rs"),
        ),
    )

    @Test
    fun aNavigationNamesTheGuidesOwnIndexNotThePlaceOfTheShownOrder() {
        assertEquals(listOf("Core", "Tests", "Glue"), sections.map { it.section.title })
        assertEquals(listOf(1, 0, 2), sections.map { it.index })
        assertEquals(ReviewNavigation(1u, null, null), sectionNavigation(sections[0]))
        assertEquals(ReviewNavigation(1u, 1u, null), itemNavigation(sections[0], 1))
        assertEquals(1, sections.shownAt(0))
        assertEquals(-1, sections.shownAt(7))
    }

    @Test
    fun theShownGuideFindsTheFileOfASectionToReviewAgainOrLeavesItToTheList() {
        assertEquals(FileSpot.InGuide(ReviewNavigation(1u, 1u, null)), fileSpot(sections, "b.rs"))
        assertEquals(FileSpot.OnlyListed("z.rs"), fileSpot(sections, "z.rs"))
        assertEquals("b.rs", sections.focusPath(ReviewNavigation(1u, 1u, null)))
        assertEquals("c.rs", sections.focusPath(ReviewNavigation(1u, null, "c.rs")))
        assertNull(sections.focusPath(ReviewNavigation(1u, null, null)))
    }

    @Test
    fun theOfferToContinueNamesTheSavedPlaceAndMovesNothingWhenTaken() {
        val place = ReviewPlace(1u, "Core", 1u, "b.rs")
        val ui = ResumeUi().read(ResumeOutcomes.read(ReviewResumeState.Continue(place)))

        val strip = ui.strip(sections, here = null)
        assertEquals(ResumeStrip.Continue(place, canJump = true), strip)
        assertEquals("Core · b.rs", place.label())
        // Taking it goes to the place as a navigation, which is only drawn: the guide sends nothing for it.
        assertEquals(ReviewNavigation(1u, 1u, "b.rs"), place.navigation())
    }

    @Test
    fun noOfferStandsWhereTheUserIsAlready() {
        val place = ReviewPlace(1u, "Core", 1u, "b.rs")
        val ui = ResumeUi().read(ResumeOutcomes.read(ReviewResumeState.Continue(place)))

        assertNull(ui.strip(sections, here = ReviewNavigation(1u, 1u, null)))
        assertNull(ui.strip(sections, here = place.navigation()))
        assertNotNull(ui.strip(sections, here = ReviewNavigation(1u, 0u, null)))
        assertNotNull(ui.strip(sections, here = ReviewNavigation(0u, null, null)))
    }

    @Test
    fun aPlaceTheShownGuideLacksIsToldButNotOfferedAsAJump() {
        val place = ReviewPlace(9u, "Elsewhere", null, null)
        val ui = ResumeUi().read(ResumeOutcomes.read(ReviewResumeState.Continue(place)))

        assertEquals(ResumeStrip.Continue(place, canJump = false), ui.strip(sections, null))
    }

    @Test
    fun anUnreadGuideOffersNothing() {
        assertNull(ResumeUi().read(ResumeOutcomes.read(ReviewResumeState.Unread)).strip(sections, null))
        assertNull(ResumeUi().strip(sections, null))
    }

    @Test
    fun aRefusedMoveShowsWhereTheOtherDeviceIsAndAdoptingItWritesNothing() {
        val mine = ReviewPlace(1u, "Core", null, null)
        val theirs = ReviewPlace(0u, "Tests", 0u, "t.rs")
        val ui = ResumeUi().read(ResumeOutcomes.read(ReviewResumeState.Continue(mine)))
            .moved(ReviewMoveOutcome.Refused(ReviewResumeState.Continue(theirs)))

        assertEquals(ResumeStrip.Elsewhere(theirs, canJump = true), ui.strip(sections, here = mine.navigation()))
        assertNull(ui.notice)
        val adopted = ui.adopted()
        assertNull(adopted.elsewhere)
        // The core already holds the other device's position, which is what is offered until it is taken.
        assertEquals(ReviewResumeState.Continue(theirs), adopted.position)
        assertNull(adopted.strip(sections, here = theirs.navigation()))
    }

    @Test
    fun aLaterReadKeepsTheOtherDevicesPositionOnlyWhileItIsTheSame() {
        val theirs = ReviewPlace(0u, "Tests", 0u, "t.rs")
        val refused = ResumeUi(known = true).moved(ReviewMoveOutcome.Refused(ReviewResumeState.Continue(theirs)))

        assertEquals(theirs, refused.read(ResumeOutcomes.read(ReviewResumeState.Continue(theirs))).elsewhere)
        assertNull(
            refused.read(ResumeOutcomes.read(ReviewResumeState.Continue(ReviewPlace(1u, "Core", null, null)))).elsewhere,
        )
    }

    @Test
    fun anAcceptedMoveAdoptsTheStateTheCoreReturned() {
        val now = ReviewPlace(1u, "Core", 0u, "a.rs")
        val ui = ResumeUi(known = true, notice = "old").moved(ReviewMoveOutcome.Moved(ReviewResumeState.Continue(now)))

        assertEquals(ReviewResumeState.Continue(now), ui.position)
        assertNull(ui.notice)
        assertNull(ui.strip(sections, here = now.navigation()))
    }

    @Test
    fun aSkippedOrQueuedNavigationChangesNothingAndAFailedOneSaysWhy() {
        val ui = ResumeUi(known = true)

        assertEquals(ui, ui.moved(ReviewMoveOutcome.Skipped))
        assertEquals(ui, ui.moved(ReviewMoveOutcome.Queued))
        assertEquals("not sent", ui.moved(ReviewMoveOutcome.Failed("not sent")).notice)
    }

    @Test
    fun aLostMoveAsksToReadThePositionAgainBeforeMovingAgain() {
        val lost = ResumeUi(known = true).moved(ReviewMoveOutcome.Lost("connection lost"))

        assertFalse(lost.canMove)
        assertEquals("connection lost", lost.notice)
        assertTrue(lost.read(ResumeOutcomes.read(ReviewResumeState.Unread)).canMove)
    }

    @Test
    fun noMoveIsSentBeforeThePositionWasRead() {
        assertFalse(ResumeUi().canMove)
        assertFalse(ResumeUi().read(ReviewResumeOutcome.Failed("down")).canMove)
        assertTrue(ResumeUi().read(ResumeOutcomes.read(ReviewResumeState.Unread)).canMove)
    }

    @Test
    fun aPositionThatIsGoneGivesItsReasonAndStrikesOutTheMissingFiles() {
        val state = ReviewResumeState.Gone(
            ReviewGoneReason.FILE_REMOVED,
            ReviewPlace(1u, "Core", 1u, "b.rs"),
            listOf(ReviewSectionRef(1u, "Core", listOf("a.rs", "b.rs")), ReviewSectionRef(2u, "Glue", listOf("g.rs"))),
            listOf("b.rs"),
        )
        val strip = ResumeUi().read(ResumeOutcomes.read(state)).strip(sections, here = null) as ResumeStrip.Gone

        assertEquals("The open file is no longer in the diff", strip.why)
        assertEquals("Core · b.rs", strip.previous)
        assertEquals(
            listOf(
                GoneSection("Core", listOf(GoneFile("a.rs", false), GoneFile("b.rs", true))),
                GoneSection("Glue", listOf(GoneFile("g.rs", false))),
            ),
            strip.sections,
        )
        // It stays until the user goes somewhere in the guide that stands.
        assertNotNull(ResumeUi().read(ResumeOutcomes.read(state)).strip(sections, here = ReviewNavigation(1u, null, null)))
    }

    @Test
    fun everyGoneReasonHasItsOwnWords() {
        val words = ReviewGoneReason.entries.map(::goneReason)

        assertEquals(words.size, words.toSet().size)
    }

    @Test
    fun aHostWithoutPositionsHidesEverythingWhicheverAnswerSaysSo() {
        val rich = ResumeUi(
            known = true,
            position = ReviewResumeState.Continue(ReviewPlace(1u, "Core", null, null)),
            since = since(),
            history = listOf(comment(1uL, notable = true)),
        )
        val outcomes = listOf(
            rich.read(ReviewResumeOutcome.Unsupported),
            rich.moved(ReviewMoveOutcome.Unsupported),
            rich.sinceRead(ReviewSinceOutcome.Unsupported),
            rich.confirmed(ReviewConfirmOutcome.Unsupported),
            rich.historyRead(ReviewHistoryOutcome.Unsupported),
        )

        for (ui in outcomes) {
            assertFalse(ui.supported)
            assertFalse(ui.canMove)
            assertNull(ui.strip(sections, null))
            assertNull(ui.since)
            assertNull(ui.history)
        }
    }

    // ------------------------------------------------------------ since

    @Test
    fun theChangesSinceAreListedByAddedChangedAndRemovedWithTheirBadges() {
        val view = since(
            file("c.rs", ReviewSinceChange.CHANGED),
            file("n.rs", ReviewSinceChange.ADDED, mention = ReviewGuideMention.LEFT_OUT),
            file("d.rs", ReviewSinceChange.REMOVED, expired = true),
            file("x.rs", ReviewSinceChange.CHANGED, mention = ReviewGuideMention.UNGUIDED),
        )

        val lists = sinceLists(view)
        assertEquals(listOf(SinceGroup.ADDED, SinceGroup.CHANGED, SinceGroup.REMOVED), lists.map { it.group })
        assertEquals(listOf("c.rs", "x.rs"), lists[1].files.map { it.path })
        assertEquals(listOf("Outside the guide"), sinceBadges(view.files[1]))
        assertEquals(listOf("History expired"), sinceBadges(view.files[2]))
        // Not being in a guide that does not exist is no badge; the core says which files the guide leaves out.
        assertEquals(emptyList<String>(), sinceBadges(view.files[3]))
        assertEquals(emptyList<String>(), sinceBadges(view.files[0]))
    }

    @Test
    fun aGroupWithNoFilesIsLeftOut() {
        assertEquals(
            listOf(SinceGroup.CHANGED),
            sinceLists(since(file("c.rs", ReviewSinceChange.CHANGED))).map { it.group },
        )
        assertEquals(emptyList<SinceList>(), sinceLists(since()))
    }

    @Test
    fun theHeadlineSaysWhenNobodyConfirmedAndWhenNothingChanged() {
        assertEquals("No review checkpoint yet", sinceHeadline(since(confirmed = null)))
        assertEquals("No changes since the last review", sinceHeadline(since()))
        assertEquals(
            "Added 1 · Changed 2 · Outside the guide 1",
            sinceHeadline(
                since(file("a", ReviewSinceChange.ADDED)).copy(added = 1u, changed = 2u, removed = 0u, leftOut = 1u),
            ),
        )
        assertEquals("3 files unchanged since confirmation", sinceUnchanged(since().copy(unchanged = 3u)))
        assertNull(sinceUnchanged(since()))
    }

    @Test
    fun confirmingShowsTheListAfterwardsAndARefusalReturnsTheListAsItStands() {
        val shown = ResumeUi(since = since(token = "t1"))

        val confirmed = shown.confirmed(ReviewConfirmOutcome.Confirmed(since(token = "t2")))
        assertEquals("t2", confirmed.since?.token)
        assertNull(confirmed.notice)

        // The next confirmation sends the token of the list shown after a refusal, never the old one.
        val refused = shown.confirmed(ReviewConfirmOutcome.Refused(since(file("n.rs", ReviewSinceChange.ADDED), token = "t3")))
        assertEquals("t3", refused.since?.token)
        assertEquals(1, refused.since?.files?.size)
        assertNotNull(refused.notice)
    }

    @Test
    fun aFailedOrLostConfirmationKeepsTheListAndSaysWhy() {
        val shown = ResumeUi(since = since(token = "t1"))

        assertEquals("t1", shown.confirmed(ReviewConfirmOutcome.Failed("no")).since?.token)
        assertEquals("no", shown.confirmed(ReviewConfirmOutcome.Failed("no")).notice)
        assertEquals("maybe", shown.confirmed(ReviewConfirmOutcome.Lost("maybe")).notice)
    }

    @Test
    fun readingTheChangesSinceNeverConfirmsAndAFailureKeepsTheLastList() {
        val shown = ResumeUi(since = since(token = "t1"))

        assertEquals("t2", shown.sinceRead(ReviewSinceOutcome.Read(since(token = "t2"))).since?.token)
        val failed = shown.sinceRead(ReviewSinceOutcome.Failed("offline"))
        assertEquals("t1", failed.since?.token)
        assertEquals("offline", failed.sinceFailure)
    }

    // ------------------------------------------------------------ comment history

    @Test
    fun onlyTheCommentsWorthShowingAreListedUnlessAllAreAsked() {
        val comments = listOf(comment(1uL, notable = false), comment(2uL, notable = true), comment(3uL, notable = true))

        assertEquals(listOf(2uL, 3uL), shownHistory(comments, all = false).map { it.id })
        assertEquals(listOf(1uL, 2uL, 3uL), shownHistory(comments, all = true).map { it.id })
    }

    @Test
    fun aCommentTellsItsPlaceAndWhatBecameOfIt() {
        val c = comment(1uL, notable = true).copy(start = 4u, end = 6u, outdated = true, edited = true, resolved = true)

        assertEquals("a.rs:4-6 (new)", historyPlace(c))
        assertEquals("a.rs:4 (old)", historyPlace(c.copy(side = ReviewSide.OLD, end = 4u)))
        assertEquals(listOf("Outdated", "Edited", "Resolved"), historyBadges(c))
        assertEquals(emptyList<String>(), historyBadges(comment(2uL, notable = false)))
    }

    @Test
    fun theSpotReadsAsSameEditedMovedOrGoneAndMovedDoesNotRebind() {
        val lines = ReviewPatch(listOf(ReviewHunk(null, "", emptyList())))

        assertEquals(lines, spotNote(ReviewSpot.Same(lines)).lines)
        assertEquals(lines, spotNote(ReviewSpot.Edited(lines)).lines)
        val moved = spotNote(ReviewSpot.Moved(lines))
        assertEquals(lines, moved.lines)
        assertTrue(moved.words.contains("remains outdated"))
        assertNull(spotNote(ReviewSpot.Gone).lines)
        assertEquals(4, listOf(ReviewSpot.Same(lines), ReviewSpot.Edited(lines), ReviewSpot.Moved(lines), ReviewSpot.Gone).map { spotNote(it).words }.toSet().size)
    }

    @Test
    fun aHistoryReadKeepsTheLastOneWhenItFails() {
        val shown = ResumeUi(history = listOf(comment(1uL, notable = true)))

        val failed = shown.historyRead(ReviewHistoryOutcome.Failed("offline"))
        assertEquals(1, failed.history?.size)
        assertEquals("offline", failed.historyFailure)
        assertEquals(0, shown.historyRead(ReviewHistoryOutcome.Read(emptyList())).history?.size)
    }

    @Test
    fun foldingAndUnfoldingASectionIsRememberedAgainstHowItStarts() {
        assertEquals(listOf(2), emptyList<Int>().toggled(2))
        assertEquals(listOf(2), listOf(2, 3).toggled(3))
        assertEquals(emptyList<Int>(), listOf(2).toggled(2))
    }

    // ------------------------------------------------------------ builders

    private fun section(title: String, kind: ReviewSectionKind, vararg paths: String) =
        ReviewSection(title, kind, "", paths.map { ReviewItem(it, null) })

    private fun file(
        path: String,
        change: ReviewSinceChange,
        mention: ReviewGuideMention = ReviewGuideMention.NAMED,
        expired: Boolean = false,
    ) = ReviewSinceFile(path, change, mention, expired, ReviewPatch(emptyList()))

    private fun since(vararg files: ReviewSinceFile, token: String = "token", confirmed: ULong? = 1uL) =
        ReviewSinceView(confirmed, token, files.toList(), 0u, 0u, 0u, 0u, 0u)

    private fun comment(id: ULong, notable: Boolean) = ReviewCommentHistory(
        id, "a.rs", ReviewSide.NEW, 1u, 1u, "now", "first", false, false, false, null, ReviewSpot.Gone, notable,
    )

    @Test
    fun guide_sections_have_distinct_stable_indices_for_list_keys_even_with_the_same_title() {
        val same = listOf(
            ReviewSection("Same", ReviewSectionKind.TEST, "", emptyList()),
            ReviewSection("Same", ReviewSectionKind.CORE, "", emptyList()),
            ReviewSection("Same", ReviewSectionKind.CORE, "", emptyList()),
        )
        val ordered = orderedGuideSections(same)
        assertEquals(setOf(0, 1, 2), ordered.map { it.index }.toSet())
        assertEquals(ordered.map { it.index }, orderedGuideSections(same).map { it.index })
    }
}

private object ResumeOutcomes {
    fun read(state: ReviewResumeState) = ReviewResumeOutcome.Read(state)
}
