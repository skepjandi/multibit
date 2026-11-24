import QtQuick
import QtTest
import "../qml/menubar/MenuBarLogic.js" as L

TestCase {
    name: "MenuBarLogic"

    readonly property var items: [
        { id: "1:10", owner: "Alpha", title: "", section: "always_hidden", movable: true, own: false },
        { id: "2:20", owner: "Beta", title: "Sync", section: "hidden", movable: true, own: false },
        { id: "3:30", owner: "Gamma", title: "", section: "hidden", movable: false, own: false },
        { id: "4:40", owner: "OpenWindow", title: "", section: "visible", movable: true, own: true },
        { id: "5:50", owner: "Delta", title: "Clock", section: "visible", movable: true, own: false }
    ]
    function ids(list) { return list.map(i => i.id) }

    function test_parseHex() {
        compare(L.formatHex(L.parseHex("#ff8800")), "#FF8800FF")
        compare(L.formatHex(L.parseHex("f80")), "#FF8800FF")
        compare(L.formatHex(L.parseHex("#f808")), "#FF880088")
        compare(L.normalizeHex("  #00112233 "), "#00112233")
        compare(L.parseHex("#12"), null)
        compare(L.parseHex("#12345"), null)
        compare(L.parseHex("zzzzzz"), null)
        compare(L.parseHex(""), null)
        compare(L.parseHex(undefined), null)
        compare(L.normalizeHex("nope"), "")
        // The alpha byte is last.
        fuzzyCompare(L.parseHex("#00000080").a, 128 / 255, 0.001)
        fuzzyCompare(L.parseHex("#FF000080").r, 1, 0.001)
    }
    function test_hsv() {
        const red = L.rgbToHsv(1, 0, 0)
        compare(red.h, 0)
        compare(red.s, 1)
        compare(red.v, 1)
        const green = L.hsvToRgb(1 / 3, 1, 1)
        fuzzyCompare(green.g, 1, 0.001)
        fuzzyCompare(green.r, 0, 0.001)
        const back = L.hsvToRgb(L.rgbToHsv(0.2, 0.5, 0.9).h, L.rgbToHsv(0.2, 0.5, 0.9).s, L.rgbToHsv(0.2, 0.5, 0.9).v)
        fuzzyCompare(back.r, 0.2, 0.001)
        fuzzyCompare(back.g, 0.5, 0.001)
        fuzzyCompare(back.b, 0.9, 0.001)
        compare(L.rgbToHsv(0, 0, 0).s, 0)
    }
    function test_merge() {
        const base = { a: 1, b: { c: 2, d: 3 } }
        const out = L.merge(base, { b: { c: 9 }, e: 4 })
        compare(out.b.c, 9)
        compare(out.b.d, 3)
        compare(out.e, 4)
        compare(base.b.c, 2)
        verify(L.isEmpty({}))
        verify(!L.isEmpty({ a: 1 }))
        compare(JSON.stringify(L.nest("appearance.tint.mode", "solid")), '{"appearance":{"tint":{"mode":"solid"}}}')
        compare(L.get({ a: { b: 5 } }, "a.b", 0), 5)
        compare(L.get({ a: 1 }, "a.b.c", "x"), "x")
    }
    function test_filter() {
        compare(ids(L.filterItems(items, "")).length, 5)
        compare(ids(L.filterItems(items, " BETA ")).join(), "2:20")
        compare(ids(L.filterItems(items, "clock")).join(), "5:50")
        compare(L.filterItems(items, "zzz").length, 0)
        compare(L.filterItems(undefined, "a").length, 0)
    }
    function test_dropTarget() {
        const laneIds = ["a", "b", "c"]
        const centers = [20, 60, 100]
        compare(JSON.stringify(L.dropTarget("hidden", laneIds, centers, 5)), '{"section":"hidden","before":"a"}')
        compare(JSON.stringify(L.dropTarget("hidden", laneIds, centers, 59)), '{"section":"hidden","before":"b"}')
        compare(JSON.stringify(L.dropTarget("hidden", laneIds, centers, 500)), '{"section":"hidden","after":"c"}')
        compare(JSON.stringify(L.dropTarget("visible", [], [], 30)), '{"section":"visible"}')
        compare(L.dropIndex(centers, 5), 0)
        compare(L.dropIndex(centers, 70), 2)
        compare(L.dropIndex(centers, 500), 3)
        compare(L.dropIndex([], 5), 0)
    }
    function test_applyMove() {
        compare(ids(L.applyMove(items, "5:50", "hidden", "3:30")).join(), "1:10,2:20,5:50,3:30,4:40")
        compare(L.applyMove(items, "5:50", "hidden", "3:30").find(i => i.id === "5:50").section, "hidden")
        compare(ids(L.applyMove(items, "1:10", "visible", undefined, "5:50")).join(), "2:20,3:30,4:40,5:50,1:10")
        // No reference: end of the target section.
        compare(ids(L.applyMove(items, "5:50", "hidden")).join(), "1:10,2:20,3:30,5:50,4:40")
        compare(ids(L.applyMove(items, "2:20", "always_hidden")).join(), "1:10,2:20,3:30,4:40,5:50")
        compare(ids(L.applyMove(items, "nope", "hidden")).length, 5)
        compare(items[4].section, "visible")
    }
    function test_keyboardMoves() {
        compare(JSON.stringify(L.moveToSection(items, "5:50", "hidden")),
                '{"id":"5:50","section":"hidden","after":"3:30"}')
        compare(JSON.stringify(L.moveToSection(items, "5:50", "always_hidden")),
                '{"id":"5:50","section":"always_hidden","after":"1:10"}')
        compare(L.moveToSection(items, "5:50", "visible"), null)
        compare(L.moveToSection(items, "nope", "hidden"), null)
        compare(JSON.stringify(L.moveWithin(items, "3:30", -1)), '{"id":"3:30","section":"hidden","before":"2:20"}')
        compare(JSON.stringify(L.moveWithin(items, "2:20", 1)), '{"id":"2:20","section":"hidden","after":"3:30"}')
        compare(L.moveWithin(items, "2:20", -1), null)
        compare(L.moveWithin(items, "3:30", 1), null)
        const lanes = ["always_hidden", "hidden", "visible"]
        compare(L.neighbourSection("hidden", -1, lanes), "always_hidden")
        compare(L.neighbourSection("visible", 1, lanes), "")
        compare(L.neighbourSection("hidden", 1, ["hidden", "visible"]), "visible")
    }
    function test_movable() {
        verify(L.isMovable(items[0]))
        verify(!L.isMovable(items[2]))
        verify(!L.isMovable(items[3]))
        verify(!L.isMovable(null))
    }
    function test_imageAndCaptions() {
        const a = { id: "1:2", frame: { x: 1, y: 2, width: 30, height: 24 } }
        const b = { id: "1:2", frame: { x: 9, y: 2, width: 30, height: 24 } }
        verify(L.imageKey(a) !== L.imageKey(b))
        compare(L.imageKey(a), L.imageKey({ id: "1:2", frame: { x: 1, y: 2, width: 30, height: 24 } }))
        compare(L.dataUrl({ png_base64: "AAAA" }), "data:image/png;base64,AAAA")
        compare(L.dataUrl(null), "")
        compare(L.captions({ owner: "Beta", title: "Sync" }).secondary, "Sync")
        compare(L.captions({ owner: "Beta", title: "Beta" }).secondary, "")
        compare(L.captions({ owner: "", title: "Only" }).primary, "Only")
    }
}
