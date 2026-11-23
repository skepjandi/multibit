import QtQuick
import QtTest
import "../qml/Format.js" as F

TestCase {
    name: "Format"

    function test_bytes() {
        compare(F.bytes(0), "0 B")
        compare(F.bytes(1536), "1.5 KB")
        compare(F.bytes(undefined), "0 B")
        compare(F.rate(1048576), "1.0 MB/s")
    }
    function test_duration() {
        compare(F.duration(65), "1:05")
        compare(F.duration(3723), "1:02:03")
        compare(F.duration(-5), "0:00")
    }
    function test_eta() {
        compare(F.etaSeconds(1000, 500, 50), 10)
        compare(F.etaSeconds(null, 500, 50), -1)
        compare(F.etaSeconds(1000, 500, 0), -1)
    }
    function test_fraction() {
        compare(F.fraction(50, 200), 0.25)
        compare(F.fraction(5, null), -1)
        compare(F.fraction(500, 200), 1)
    }
    function test_paths() {
        compare(F.basename("/a/b/c.png"), "c.png")
        compare(F.basename("C:\\a\\b.png"), "b.png")
        compare(F.fileUrl("/a b/c.png"), "file:///a%20b/c.png")
        compare(F.fileUrl("C:\\x\\y.png"), "file:///C:/x/y.png")
    }
    function test_misc() {
        compare(F.uptime(90061), "1d 1h 1m")
        compare(F.ratio(50, 200), 25)
        compare(F.ratio(1, 0), 0)
        compare(F.tail([1, 2, 3], 2).length, 2)
    }
}
