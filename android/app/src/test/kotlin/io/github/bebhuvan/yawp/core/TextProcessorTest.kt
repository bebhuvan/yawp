package io.github.bebhuvan.yawp.core

import org.junit.Assert.assertEquals
import org.junit.Test

class TextProcessorTest {
    @Test
    fun collapsesWhitespaceAndAppendsSingleTrailingSpace() {
        assertEquals("Hello, world. ", TextProcessor.forTyping("  Hello,   world. "))
        assertEquals(
            "First line.\n\nSecond line. ",
            TextProcessor.forTyping("  First line.\n\n  Second   line. "),
        )
    }

    @Test
    fun spokenCommandsInsertBreaksScratchClausesAndDropFillers() {
        assertEquals(
            "Hello world.\n\nSecond thought.",
            TextProcessor.applySpokenCommands("Hello world. New paragraph Second thought.", false),
        )
        assertEquals(
            "Line one\nline two",
            TextProcessor.applySpokenCommands("Line one new line line two", false),
        )
        assertEquals(
            "First sentence. Right idea.",
            TextProcessor.applySpokenCommands("First sentence. Wrong idea scratch that Right idea.", false),
        )
        assertEquals(
            "so I think yes",
            TextProcessor.applySpokenCommands("Um so uh I think hmm yes", true),
        )
        assertEquals(
            "Um so I think",
            TextProcessor.applySpokenCommands("Um so I think", false),
        )
    }

    @Test
    fun tidyTextPreservesNewlinesAcrossWordReplacements() {
        val rules = listOf(WordReplacement("bhuvan", "Bhuvanesh"))
        assertEquals(
            "Hello Bhuvanesh.\n\nNext line.",
            TextProcessor.tidyText(
                raw = "um Hello bhuvan. new paragraph Next line.",
                rules = rules,
                spokenCommands = true,
                dropFillers = true,
            ),
        )
    }

    @Test
    fun silenceProducesEmptyString() {
        assertEquals("", TextProcessor.forTyping(""))
        assertEquals("", TextProcessor.forTyping(" \t\n "))
    }

    @Test
    fun keepsNonLatinTextIntact() {
        assertEquals("नमस्ते दुनिया ", TextProcessor.forTyping("नमस्ते  दुनिया"))
    }

    @Test
    fun replacesWholeWordsInAnyCaseKeepingPunctuation() {
        val rules = listOf(
            WordReplacement("hex", "Hex"),
            WordReplacement("bhuvan", "Bhuvanesh"),
        )
        assertEquals(
            "Try Hex, Hex and hexagon. Bhuvanesh?",
            TextProcessor.replaceWords("Try hex, HEX and hexagon. Bhuvan?", rules),
        )
    }

    @Test
    fun longerPhrasesWinOverShorterOnes() {
        val rules = listOf(
            WordReplacement("handy", "Handy"),
            WordReplacement("handy hex", "Handy, Hex"),
        )
        assertEquals(
            "check Handy, Hex. Handy too",
            TextProcessor.replaceWords("check handy hex. handy too", rules),
        )
    }

    @Test
    fun emptyReplacementRemovesWordAndItsPunctuation() {
        val rules = listOf(WordReplacement("um", ""))
        assertEquals("so we go", TextProcessor.replaceWords("um so we go", rules))
        assertEquals("So, we go", TextProcessor.replaceWords("So, um, we go", rules))
    }

    @Test
    fun punctuationOnlyRulesAreIgnored() {
        val rules = listOf(WordReplacement("  ", "x"), WordReplacement("-", "x"))
        assertEquals("a - b", TextProcessor.replaceWords("a - b", rules))
    }

    @Test
    fun indicViramaStaysWordInternalWhileDandaIsEdgePunctuation() {
        val rules = listOf(
            WordReplacement("सत्", "सत्य"),
            WordReplacement("தமிழ்", "தமிழ்நாடு"),
        )
        assertEquals("सत्य।", TextProcessor.replaceWords("सत्।", rules))
        assertEquals("தமிழ்நாடு,", TextProcessor.replaceWords("தமிழ்,", rules))
    }

    @Test
    fun indicCombiningMarksStayPartOfWordWhileDandasAreEdges() {
        assertEquals("है", TextProcessor.trimmed("है"))
        assertEquals("हो", TextProcessor.trimmed("हो"))
        assertEquals(true, TextProcessor.trimmed("है") != TextProcessor.trimmed("हो"))
        assertEquals("माँ", TextProcessor.trimmed("माँ"))
        assertEquals("हिंदी", TextProcessor.trimmed("हिंदी"))
        assertEquals("प्रातः", TextProcessor.trimmed("।प्रातः॥"))
        val rules = listOf(WordReplacement("नमस्ते", "Namaste"))
        assertEquals("Namaste", TextProcessor.replaceWords("नमस्ते", rules))
        assertEquals("Namaste।", TextProcessor.replaceWords("नमस्ते।", rules))
        assertEquals("Namaste॥", TextProcessor.replaceWords("नमस्ते॥", rules))
        assertEquals("", TextProcessor.trimmed("☺️"))
        assertEquals("a", TextProcessor.trimmed("a\u0301"))
        assertEquals("ดี", TextProcessor.trimmed("ดี"))
        assertEquals("ดู", TextProcessor.trimmed("ดู"))
        assertEquals(true, TextProcessor.trimmed("ดี") != TextProcessor.trimmed("ดู"))
    }

    @Test
    fun scratchThatAfterBreakUndoesOnlyTheBreakMatchingDesktopCore() {
        assertEquals(
            "keep this",
            TextProcessor.applySpokenCommands("keep this new line scratch that", dropFillers = false),
        )
        assertEquals(
            "keep this",
            TextProcessor.applySpokenCommands("keep this new paragraph scratch that", dropFillers = false),
        )
        assertEquals(
            "first line\nright words",
            TextProcessor.applySpokenCommands(
                "first line new line wrong words scratch that right words",
                dropFillers = false,
            ),
        )
    }
}
