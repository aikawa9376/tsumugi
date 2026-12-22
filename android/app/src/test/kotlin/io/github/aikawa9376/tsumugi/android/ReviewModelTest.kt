package io.github.aikawa9376.tsumugi.android

import org.junit.Assert.assertSame
import org.junit.Assert.assertNull
import io.github.aikawa9376.tsumugi.core.ReviewPatch
import io.github.aikawa9376.tsumugi.core.ReviewFile
import io.github.aikawa9376.tsumugi.core.ReviewHunk
import io.github.aikawa9376.tsumugi.core.ReviewItem
import io.github.aikawa9376.tsumugi.core.ReviewSection
import io.github.aikawa9376.tsumugi.core.ReviewSectionKind
import io.github.aikawa9376.tsumugi.core.ReviewSide
import io.github.aikawa9376.tsumugi.core.ReviewTarget
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ReviewModelTest {
    @Test
    fun coreAndSupportingComeFirstAndGlueAndTestsStartFolded() {
        val sections = listOf(
            section("Tests", ReviewSectionKind.TEST),
            section("Support A", ReviewSectionKind.SUPPORTING),
            section("Glue", ReviewSectionKind.GLUE),
            section("Core A", ReviewSectionKind.CORE),
            section("Support B", ReviewSectionKind.SUPPORTING),
        )

        assertEquals(listOf("Core A", "Support A", "Support B", "Tests", "Glue"), orderedReviewSections(sections).map { it.title })
        assertEquals(listOf(true, false, true, false, false), sections.map { !it.initiallyOpen() })
    }

    @Test
    fun aGuideItemNamesOnlyItsHunksAndAnOmittedListKeepsTheWholeFile() {
        val hunks = listOf(
            ReviewHunk(null, "", emptyList()),
            ReviewHunk(1u, "@@ 1 @@", emptyList()),
            ReviewHunk(2u, "@@ 2 @@", emptyList()),
            ReviewHunk(3u, "@@ 3 @@", emptyList()),
        )
        assertEquals(listOf(3u, 1u), ReviewItem("a.rs", listOf(3u, 1u, 7u)).shownHunks(hunks).map { it.number })
        assertEquals(hunks, ReviewItem("a.rs", null).shownHunks(hunks))
    }

    @Test
    fun draftsStayWithTheirChangeFileSideAndOriginalLineUntilSaved() {
        val line = ReviewDraftLine(
            "machine", ReviewTarget("/work", "base"), "a.rs", ReviewSide.NEW, 3u, "original",
        )
        val elsewhere = listOf(
            line.copy(machine = "other"),
            line.copy(target = line.target.copy(base = "new base")),
            line.copy(path = "b.rs"),
            line.copy(side = ReviewSide.OLD),
            line.copy(number = 4u),
            line.copy(quoted = "changed"),
        )
        val drafts = elsewhere.fold(ReviewDrafts()) { state, key -> state.edited(key, key.toString()) }
            .edited(line, "draft")

        assertEquals("draft", drafts[line])
        assertTrue(elsewhere.all { drafts[it] == it.toString() })
        assertEquals("", drafts.saved(line, "draft")[line])
        assertEquals("newer", drafts.edited(line, "newer").saved(line, "draft")[line])
        assertEquals(drafts[elsewhere[0]], drafts.saved(line, "draft")[elsewhere[0]])
    }

    @Test
    fun theReviewPageFollowsTheTimelineOnlyWhenSupported() {
        assertFalse(DetailPage.pages(false).contains(DetailPage.Review))
        assertEquals(DetailPage.Timeline, DetailPage.at(2))
        assertEquals(DetailPage.Review, DetailPage.at(2, review = true))
    }

    private fun section(title: String, kind: ReviewSectionKind) = ReviewSection(title, kind, "", emptyList())

    @Test
    fun a_diff_read_is_kept_for_its_own_content_and_the_one_used_longest_ago_goes_first() {
        val target = ReviewTarget("/work", "base")
        fun file(path: String, digest: String = "1") = ReviewFile(path = path, added = 1u, removed = 0u, digest = digest, viewed = false)
        val patches = ReviewPatches(limit = 2)
        val first = ReviewPatch(emptyList())
        patches.put(target, file("a"), first)
        assertSame(first, patches[target, file("a")])
        assertNull(patches[target, file("a", digest = "2")])
        assertNull(patches[ReviewTarget("/work", "other"), file("a")])

        patches.put(target, file("b"), ReviewPatch(emptyList()))
        patches[target, file("a")]
        patches.put(target, file("c"), ReviewPatch(emptyList()))
        assertSame(first, patches[target, file("a")])
        assertNull(patches[target, file("b")])
    }
}
