import QtQuick

Item {
  property var bar: null
  property string moduleName: ""
  property var anchorItem: null
  property bool daemonUnavailable: false
  property bool opened: false
  property bool popoutSwitchClosing: false

  function open() { opened = true }
  function close() { opened = false }
  function closeForPopoutSwitch() {
    popoutSwitchClosing = true
    close()
    popoutSwitchClosing = false
  }
  function toggle() { opened = !opened }
  function switchPanel(direction) { return false }
}
