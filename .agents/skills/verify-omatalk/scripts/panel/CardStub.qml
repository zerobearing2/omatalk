import QtQuick
import qs.Commons as Commons
import qs.Commons

// Stands in for the shell's KeyboardPanel, which needs a bar and a screen.
Rectangle {
  property var anchorItem
  property var owner
  property var bar
  property bool open: false
  property var focusTarget
  property int contentWidth: 340
  property int contentHeight: 200
  function fittedContentWidth(w) { return w }
  function fittedContentHeight(h) { return h }
  default property alias contentItem: holder.children
  width: contentWidth + 2 * Style.space(14)
  height: contentHeight + 2 * Style.space(14)
  color: Commons.Color.popups.background
  radius: Style.space(12)
  border.color: Commons.Color.popups.border
  border.width: 1
  Item { id: holder; x: Style.space(14); y: Style.space(14); width: parent.contentWidth; height: parent.contentHeight }
}
