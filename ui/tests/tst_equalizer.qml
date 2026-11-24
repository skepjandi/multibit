import QtQuick
import QtTest
import "../qml/equalizer/EqualizerLogic.js" as L

TestCase {
    name: "EqualizerLogic"

    function test_kindsAndDefaults() {
        compare(L.normKind("elseif"), "else_if")
        compare(L.normKind("endif"), "end_if")
        compare(L.normKind("filter"), "filter")
        for (const kind of L.ADDABLE)
            compare(L.defaultItem(kind).kind, kind)
        const f = L.defaultItem("filter")
        compare(f.ftype, "PK")
        compare(f.coefficients.length, 0)
        compare(L.defaultItem("else_if").expression, "true")
        verify(L.isSwitchable("filter"))
        verify(!L.isSwitchable("device"))
        verify(!L.isSwitchable("endif"))
    }

    function test_listEdits() {
        const a = [{ kind: "preamp", gain_db: -1 }, { kind: "else" }, { kind: "end_if" }]
        const b = L.updateItem(a, 0, { gain_db: -4 })
        compare(b[0].gain_db, -4)
        compare(a[0].gain_db, -1)
        compare(L.updateItem(a, 5, { gain_db: 1 }), a)
        compare(L.moveItem(a, 0, 1)[1].kind, "preamp")
        compare(L.moveItem(a, 0, -1), a)
        compare(L.moveItem(a, 2, 1), a)
        compare(L.insertItem(a, 1, { kind: "raw" })[1].kind, "raw")
        compare(L.insertItem(a, 99, { kind: "raw" }).length, 4)
        compare(L.removeItem(a, 1).length, 2)
    }

    function test_depths() {
        const kinds = ["preamp", "if", "filter", "else_if", "if", "delay", "end_if", "else", "copy", "end_if", "end_if", "end_if", "preamp"]
        compare(L.depths(kinds.map(k => ({ kind: k }))), [0, 0, 1, 0, 1, 2, 1, 0, 1, 0, 0, 0, 0])
        compare(L.depths([{ kind: "elseif" }, { kind: "if" }, { kind: "endif" }]), [0, 0, 0])
    }

    function test_numbers() {
        compare(L.fmt(50), "50")
        compare(L.fmt(0.1 + 0.2), "0.3")
        compare(L.fmt(null), "")
        compare(L.fmt(NaN), "")
        compare(L.parseNum(" -3.5 "), -3.5)
        compare(L.parseNum("2,5"), 2.5)
        compare(L.parseNum("1e3"), 1000)
        compare(L.parseNum("."), null)
        compare(L.parseNum("abc"), null)
        compare(L.parseNum(""), null)
        compare(L.freqLabel(20), "20")
        compare(L.freqLabel(1000), "1k")
        compare(L.freqLabel(2500), "2.5k")
        compare(L.dbLabel(3), "+3.0")
        compare(L.dbLabel(-0.04), "0.0")
        compare(L.dbLabel(undefined), "\u2013")
        compare(L.latencyLabel(5.25), "5.3 ms")
        compare(L.latencyLabel(120.4), "120 ms")
    }

    function test_formatLine() {
        compare(L.formatLine(null), "")
        compare(L.formatLine({ input_name: "Cable", output_name: "Speakers", sample_rate: 48000, in_channels: 2, out_channels: 2 }),
            "Cable \u2192 Speakers \u00b7 48 kHz \u00b7 2 ch")
        compare(L.formatLine({ input_name: "A", output_name: "B", sample_rate: 44100, in_channels: 2, out_channels: 6 }),
            "A \u2192 B \u00b7 44.1 kHz \u00b7 2 \u2192 6 ch")
    }

    function test_meters() {
        compare(L.meterFraction(-120), 0)
        compare(L.meterFraction(-30), 0.5)
        compare(L.meterFraction(3), 1)
        compare(L.meterTone(-20), "ok")
        compare(L.meterTone(-3), "warn")
        compare(L.meterTone(-0.5), "bad")
        compare(L.peakLabel(-120), "\u2013\u2013")
        compare(L.peakLabel(-3.04), "-3.0")
    }

    function test_filterRules() {
        verify(L.filterRule("PK").gain)
        verify(!L.filterRule("LP").gain)
        compare(L.filterRule("LS").slope, "variant")
        compare(L.filterRule("LSC").slope, "octave")
        verify(L.filterRule("IIR").iir)
        compare(L.filterRule("peq").q, "either")

        const types = L.filterTypes({ filter_types: [
            { type: "PK" }, { type: "LS" }, { type: "LS 6dB" }, { type: "HS" }, { type: "IIR" }] }, "NO")
        compare(types.map(t => t.type), ["PK", "LS", "LSC", "HS", "HSC", "IIR", "NO"])
        compare(L.filterTypes(null, "").length, 11)
    }

    function test_changeFilterType() {
        const pk = { enabled: false, ftype: "PK", fc: 440, gain: -2, q: 4, coefficients: [] }
        const hp = L.changeFilterType(pk, "HP")
        compare(hp.ftype, "HP")
        compare(hp.fc, 440)
        compare(hp.gain, null)
        compare(hp.q, 4)
        compare(hp.enabled, false)
        const shelf = L.changeFilterType(pk, "LSC")
        compare(shelf.gain, -2)
        compare(shelf.slope, 12)
        compare(shelf.q, null)
        const iir = L.changeFilterType(pk, "IIR")
        compare(iir.order, 1)
        compare(iir.coefficients, [1, 0, 1, 0])
        compare(iir.fc, null)
        const bw = L.changeFilterType({ enabled: true, ftype: "NO", fc: 60, q: null, bw_oct: 0.5 }, "PK")
        compare(bw.q, null)
        compare(bw.bw_oct, 0.5)
        compare(L.qMode(bw), "bw")
        compare(L.qMode(pk), "q")
    }

    function test_coefficients() {
        compare(L.parseCoefficients("1 0, 1;0"), [1, 0, 1, 0])
        compare(L.parseCoefficients("1 x"), null)
        compare(L.parseCoefficients(""), [])
        compare(L.coefficientsText([1, 0.5, -2]), "1 0.5 -2")
        compare(L.iirProblem({ order: 1, coefficients: [1, 0, 1, 0] }), "")
        verify(L.iirProblem({ order: 2, coefficients: [1, 0] }).indexOf("6") >= 0)
        compare(L.iirProblem({ coefficients: [] }), "Order missing")
    }

    function test_points() {
        const ok = L.parsePoints("1000 0; 25 6\n 250, -3")
        compare(ok.error, "")
        compare(ok.points, [[25, 6], [250, -3], [1000, 0]])
        verify(L.parsePoints("1000").error !== "")
        verify(L.parsePoints("a b").error !== "")
        verify(L.parsePoints("0 3").error !== "")
        compare(L.parsePoints("").points.length, 0)
        compare(L.pointsText([[25, 6], [1000.5, 0]]), "25 6; 1000.5 0")
        compare(L.parsePoints(L.pointsText(ok.points)).points, ok.points)
    }

    function test_graphicBands() {
        compare(L.ISO_BANDS.length, 31)
        const pts = [[100, 0], [1000, 6]]
        compare(L.interpolateDb(pts, 50), 0)
        compare(L.interpolateDb(pts, 5000), 6)
        const mid = L.interpolateDb(pts, Math.sqrt(100 * 1000))
        verify(Math.abs(mid - 3) < 1e-9)
        const grid = L.resampleIso(pts)
        compare(grid.length, 31)
        compare(grid[0], [20, 0])
        compare(grid[17], [1000, 6])
        compare(L.bandRange([[1, 3]]), 12)
        compare(L.bandRange([[1, -13]]), 18)
        const next = L.setBandGain(pts, 1, 99)
        compare(next[1][1], 60)
        compare(pts[1][1], 6)
    }

    function test_delayAndVst() {
        compare(L.delayMs({ value: 2.5, unit: "ms" }, 48000), 2.5)
        compare(L.delayMs({ value: 48, unit: "samples" }, 48000), 1)
        compare(L.delayMs({ value: 48, unit: "samples" }, 0), null)
        const params = [["A", 1], ["B", 2]]
        compare(L.setParam(params, 1, { value: 5 }), [["A", 1], ["B", 5]])
        compare(L.setParam(params, 0, { name: "Z" })[0], ["Z", 1])
        compare(L.addParam(params).length, 3)
        compare(L.removeParam(params, 0), [["B", 2]])
        compare(L.chunkSize("AQID"), 3)
        compare(L.chunkSize("AQI="), 2)
        compare(L.chunkSize(null), 0)
    }

    function test_names() {
        const catalog = { channel_layouts: [
            { channels: 2, names: [{ name: "L", index: 0 }, { name: "R", index: 1 }] },
            { channels: 4, names: [{ name: "L", index: 0 }, { name: "R", index: 1 }, { name: "RL", index: 2 }] }] }
        compare(L.channelNames(catalog), ["all", "L", "R", "RL"])
        compare(L.channelNames(null), ["all"])
        compare(L.appendToken("L", "R"), "L R")
        compare(L.appendToken("L R", "R"), "L R")
        compare(L.appendToken("", "C"), "C")
        compare(L.appendList("A B", "C D", "; "), "A B; C D")
        compare(L.appendList("A B; C D", "C D", "; "), "A B; C D")
        compare(L.appendList("", "all", "; "), "all")
    }

    function test_diagnostics() {
        const diags = [
            { file: "config.txt", line: 2, severity: "warning", message: "w" },
            { file: "config.txt", line: 2, severity: "error", message: "e" },
            { file: "other.txt", line: 5, severity: "error", message: "x" },
            { file: "", line: 7, severity: "warning", message: "y" }]
        const map = L.diagnosticsByLine(diags, "config.txt")
        compare(map[2].severity, "error")
        compare(map[5], undefined)
        compare(map[7].message, "y")
        compare(L.countSeverity(diags, "error"), 2)
    }

    function test_chart() {
        compare(L.freqPosition(20, 20, 20000), 0)
        compare(L.freqPosition(20000, 20, 20000), 1)
        verify(Math.abs(L.freqPosition(632.45553, 20, 20000) - 0.5) < 1e-6)
        const axis = L.dbAxis([{ response_db: [-1, 2.5, 0] }])
        compare(axis.step, 3)
        compare(axis.min, -3)
        compare(axis.max, 3)
        const flat = L.dbAxis([{ response_db: [0, 0] }])
        verify(flat.max > 0 && flat.min < 0)
        const chans = [{ index: 0, response_db: [1, 4] }, { index: 1, response_db: [9] }]
        compare(L.visibleChannels(chans, { 1: false }).length, 1)
        compare(L.visibleChannels(chans, null).length, 2)
        compare(L.selectedPeak(chans, { 1: false }), 4)
        compare(L.selectedPeak(chans, null), 9)
        compare(L.selectedPeak([], null), null)
    }
}
