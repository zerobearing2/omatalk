import QtQuick
import QtTest
import Quickshell

TestCase {
  name: "OmatalkBarWidget"

  Loader {
    id: loader
    source: Qt.resolvedUrl("../../BarWidget.qml")
  }

  QtObject {
    id: fakeBar
    property var activePopout: null
    property var switchedFrom: null
    function requestPopout(owner) {
      if (activePopout === owner) return
      if (activePopout) activePopout.closeForPopoutSwitch()
      activePopout = owner
    }
    function releasePopout(owner) { if (activePopout === owner) activePopout = null }
    function switchPanelFrom(owner, direction) { switchedFrom = owner; return true }
  }

  QtObject {
    id: otherPanel
    function closeForPopoutSwitch() {}
  }

  property var widget: loader.item
  readonly property string usrBin: "/usr/bin/omatalk"

  function init() {
    fakeBar.activePopout = null
    fakeBar.switchedFrom = null
    Quickshell.envValues = { "XDG_RUNTIME_DIR": "/tmp" }
    loader.active = false
    loader.active = true
    tryCompare(loader, "status", Loader.Ready)
    verify(widget !== null)
  }

  function test_the_panel_uses_the_package_binary() {
    compare(widget.panelItem.launcherPath, usrBin)
  }

  function test_a_daemon_error_marks_the_widget_and_panel_unavailable() {
    compare(widget.daemonUnavailable, false)
    widget.applyState("error\n")
    compare(widget.daemonUnavailable, true)
    compare(widget.panelItem.daemonUnavailable, true)
  }

  function test_the_panel_shows_the_bar_glyph() {
    compare(widget.panelItem.glyph, widget.glyph)
    verify(widget.glyph !== "")
  }

  function test_the_panel_status_line_follows_the_daemon_state() {
    compare(widget.panelItem.statusLine, "Local TTS · F8 to speak")

    widget.applyState("speaking")
    compare(widget.panelItem.daemonState, "speaking")
    compare(widget.panelItem.statusLine, "Speaking…")

    widget.applyState("error")
    compare(widget.panelItem.statusLine, "Daemon not running")

    widget.applyState("idle")
    compare(widget.panelItem.statusLine, "Local TTS · F8 to speak")
  }

  function test_the_bar_sees_the_widget_as_the_open_panel() {
    widget.bar = fakeBar
    widget.open()
    compare(fakeBar.activePopout, widget)
    widget.close()
    compare(fakeBar.activePopout, null)
  }

  function test_another_panel_taking_over_closes_this_one() {
    widget.bar = fakeBar
    widget.open()
    fakeBar.requestPopout(otherPanel)
    compare(widget.opened, false)
    compare(fakeBar.activePopout, otherPanel)
  }

  function test_tab_switches_from_the_widget() {
    widget.bar = fakeBar
    widget.open()
    verify(widget.panelItem.switchPanel(1))
    compare(fakeBar.switchedFrom, widget)
  }
}
