import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import OWStyle
import "EqualizerLogic.js" as L

// Fields of a Filter line. Which ones show follows the type (FILTER_RULES).
Flow {
    id: fields
    property var item: ({})
    property var catalog: ({})
    signal patch(var values)

    readonly property var rule: L.filterRule(item.ftype)
    readonly property var types: L.filterTypes(catalog, item.ftype)
    readonly property string qKind: L.qMode(item)
    spacing: 10

    ComboBox {
        id: typeBox
        width: 150
        model: fields.types.map(t => t.type + "  " + t.name)
        displayText: fields.item.ftype || ""
        currentIndex: fields.types.findIndex(t => t.type === String(fields.item.ftype || "").toUpperCase())
        Accessible.name: qsTr("Filter type")
        onActivated: index => fields.patch(L.changeFilterType(fields.item, fields.types[index].type))
    }

    EqNumField {
        visible: fields.rule.fc === true
        label: qsTr("Fc"); unit: qsTr("Hz")
        value: fields.item.fc
        onEdited: v => fields.patch({ fc: v })
    }
    EqNumField {
        visible: fields.rule.gain === true
        label: qsTr("Gain"); unit: qsTr("dB")
        value: fields.item.gain
        onEdited: v => fields.patch({ gain: v })
    }

    // Peaking: Q or bandwidth in octaves, one of the two.
    ComboBox {
        visible: fields.rule.q === "either"
        width: 100
        model: [qsTr("Q"), qsTr("BW oct")]
        currentIndex: fields.qKind === "bw" ? 1 : 0
        Accessible.name: qsTr("Width as Q or bandwidth")
        onActivated: index => fields.patch(index === 1
            ? { q: null, bw_oct: fields.item.bw_oct !== null && fields.item.bw_oct !== undefined ? fields.item.bw_oct : 1 }
            : { bw_oct: null, q: fields.item.q !== null && fields.item.q !== undefined ? fields.item.q : 1 })
    }
    EqNumField {
        visible: fields.rule.q === "either" && fields.qKind === "q"
        label: ""
        value: fields.item.q
        onEdited: v => fields.patch({ q: v })
    }
    EqNumField {
        visible: fields.rule.q === "either" && fields.qKind === "bw"
        unit: qsTr("oct")
        value: fields.item.bw_oct
        onEdited: v => fields.patch({ bw_oct: v })
    }

    // Other types: Q, optional unless the type needs it. Shelves with a 6/12 dB variant have none.
    EqNumField {
        visible: (fields.rule.q === "optional" && !(fields.rule.slope === "variant" && fields.item.slope !== null && fields.item.slope !== undefined))
            || fields.rule.q === "required"
        label: qsTr("Q")
        optional: fields.rule.q === "optional"
        value: fields.item.q
        onEdited: v => fields.patch({ q: v })
    }

    ComboBox {
        visible: fields.rule.slope === "variant"
        width: 120
        model: [qsTr("Q-based"), qsTr("6 dB"), qsTr("12 dB")]
        currentIndex: fields.item.slope === 6 ? 1 : fields.item.slope === 12 ? 2 : 0
        Accessible.name: qsTr("Shelf variant")
        onActivated: index => fields.patch(index === 0 ? { slope: null } : { slope: index === 1 ? 6 : 12, q: null })
    }
    EqNumField {
        visible: fields.rule.slope === "octave"
        label: qsTr("Slope"); unit: qsTr("dB/oct")
        fieldWidth: 60
        value: fields.item.slope
        onEdited: v => fields.patch({ slope: v })
    }

    // IIR: order and the b/a coefficients as one list.
    EqNumField {
        visible: fields.rule.iir === true
        label: qsTr("Order")
        fieldWidth: 46
        value: fields.item.order
        onEdited: v => { if (v >= 0 && v === Math.floor(v)) fields.patch({ order: v }) }
    }
    EqTextField {
        visible: fields.rule.iir === true
        width: Math.max(260, fields.width - 380)
        label: qsTr("Coeffs")
        value: L.coefficientsText(fields.item.coefficients)
        placeholder: qsTr("b0 b1 ... a0 a1 ...")
        tip: qsTr("Numerator then denominator coefficients; an order N filter needs 2 x (N + 1)")
        onEdited: text => {
            const list = L.parseCoefficients(text)
            if (list !== null)
                fields.patch({ coefficients: list })
        }
    }
    Text {
        visible: fields.rule.iir === true && L.iirProblem(fields.item) !== ""
        text: L.iirProblem(fields.item)
        font.family: Theme.mono
        font.pixelSize: 11
        color: Theme.warn
        height: 28
        verticalAlignment: Text.AlignVCenter
    }
}
