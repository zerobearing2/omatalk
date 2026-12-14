import QtQuick

Item {
  id: root
  property var anchorItem
  property var owner
  property var bar
  property bool open: false
  property var focusTarget
  property int contentWidth
  property int contentHeight

  readonly property var coordinatorKey: owner || root
  onOpenChanged: {
    if (!bar) return
    if (open) bar.requestPopout(coordinatorKey)
    else if (bar.activePopout === coordinatorKey) bar.releasePopout(coordinatorKey)
  }

  function fittedContentWidth(w) { return w }
  function fittedContentHeight(h) { return h }
}
