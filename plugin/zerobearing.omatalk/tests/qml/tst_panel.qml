import QtQuick
import QtTest
import Quickshell
import Quickshell.Io

TestCase {
  name: "OmatalkPanel"
  visible: true

  Loader {
    id: loader
    source: Qt.resolvedUrl("../../Panel.qml")
  }

  property var panel: loader.item
  readonly property string launcherBin: "/usr/bin/omatalk"

  function init() {
    Quickshell.envValues = { "XDG_RUNTIME_DIR": "/tmp" }
    loader.active = false
    loader.active = true
    tryCompare(loader, "status", Loader.Ready)
    verify(panel !== null)
  }

  function commandLine(process) {
    var parts = []
    for (var i = 0; i < process.command.length; i++) parts.push(String(process.command[i]))
    return parts.join(" ")
  }

  function findProc(needle) {
    for (var i = 0; i < ProcessRegistry.processes.length; i++) {
      var process = ProcessRegistry.processes[i]
      if (commandLine(process).indexOf(needle) !== -1) return process
    }
    return null
  }

  function hero() { return findChild(panel, "omatalkHero") }

  function test_sample_and_snap() {
    compare(panel.sampleTextFor("af_bella"), "Hi, I'm bella. This is what I sound like.")
    compare(panel.snapSpeed(1.73), 1.7)
    compare(panel.snapWakeLead(626), 650)
    compare(panel.snapWakeLead(624), 600)
    compare(panel.snapWakeLead(-30), 0)
    compare(panel.snapWakeLead(2030), 2000)
    compare(panel.wakeLeadLabel(0), "Off")
    compare(panel.wakeLeadLabel(650), "650 ms")
    verify(panel.isEnglishVoice("bf_emma"))
    verify(!panel.isEnglishVoice("jf_alpha"))
  }


  function test_refresh_fills_config_and_version() {
    compare(panel.daemonVersion, "unknown")
    panel.refresh()
    findProc("config voices --json").complete(0, '["af_heart","jf_skip","am_test"]', "")
    findProc("config get --json").complete(0, '{"voice":"af_heart","speed":1.25}', "")
    findProc("omatalk version").complete(0, "0.2.1-test\n", "")
    compare(panel.voiceOptions, ["af_heart", "am_test"])
    compare(panel.voice, "af_heart")
    compare(panel.speed, 1.25)
    compare(panel.daemonVersion, "0.2.1-test")
    compare(hero().detail, "0.2.1-test")
  }

  function test_refresh_fills_media_pause_and_wake_lead() {
    compare(panel.pauseMedia, true)
    compare(panel.wakeLeadMs, 650)
    panel.refresh()
    findProc("config get --json").complete(
      0, '{"voice":"af_heart","speed":1.0,"pause_media":false,"wake_lead_ms":0}', "")
    compare(panel.pauseMedia, false)
    compare(panel.wakeLeadMs, 0)
  }

  function test_get_without_the_new_keys_keeps_the_defaults() {
    panel.refresh()
    findProc("config get --json").complete(0, '{"voice":"af_heart","speed":1.0}', "")
    compare(panel.pauseMedia, true)
    compare(panel.wakeLeadMs, 650)
  }

  function test_failed_version_is_unknown() {
    panel.refresh()
    findProc("omatalk version").complete(1, "", "nope")
    compare(panel.daemonVersion, "unknown")
    compare(hero().detail, "unknown")
  }

  function test_choosing_a_voice_saves_and_previews_it() {
    findChild(panel, "omatalkVoiceDropdown").changed("bf_emma")
    compare(panel.voice, "bf_emma")
    compare(commandLine(findProc("config set voice")), launcherBin + " config set voice bf_emma")
    compare(
      commandLine(findProc("speak --voice")),
      launcherBin + " speak --voice bf_emma Hi, I'm emma. This is what I sound like."
    )
  }

  function test_the_speed_slider_saves_the_snapped_value() {
    findChild(panel, "omatalkSpeedSlider").released(1.73)
    compare(panel.speed, 1.7)
    compare(commandLine(findProc("config set speed")), launcherBin + " config set speed 1.7")
  }

  function test_a_failed_save_shows_its_error_until_a_save_succeeds() {
    var toggle = findChild(panel, "omatalkPauseMediaToggle")
    var error = findChild(panel, "omatalkPauseMediaError")
    toggle.clicked()
    findProc("config set pause_media").complete(1, "", "false: nope\n")
    compare(error.text, "false: nope")
    toggle.clicked()
    findProc("config set pause_media").complete(0, "", "")
    compare(error.text, "")

    var slider = findChild(panel, "omatalkWakeLeadSlider")
    error = findChild(panel, "omatalkWakeLeadError")
    slider.released(650)
    findProc("config set wake_lead_ms").complete(1, "", "bad\n")
    compare(error.text, "bad")
    compare(findChild(panel, "omatalkPauseMediaError").text, "")
    slider.released(700)
    findProc("config set wake_lead_ms").complete(0, "", "")
    compare(error.text, "")
  }

  function test_controls_drive_the_setters() {
    var toggle = findChild(panel, "omatalkPauseMediaToggle")
    var slider = findChild(panel, "omatalkWakeLeadSlider")
    verify(toggle !== null)
    verify(slider !== null)
    compare(toggle.label, "Pause media while speaking")

    toggle.clicked()
    compare(commandLine(findProc("config set pause_media")), launcherBin + " config set pause_media false")
    compare(toggle.checked, false)
    toggle.clicked()
    compare(commandLine(findProc("config set pause_media")), launcherBin + " config set pause_media true")

    slider.released(1233)
    compare(commandLine(findProc("config set wake_lead_ms")), launcherBin + " config set wake_lead_ms 1250")
    compare(slider.maximum, 2000)
    compare(slider.step, 50)
  }

  function test_controls_show_what_get_returned() {
    panel.refresh()
    findProc("config get --json").complete(
      0, '{"voice":"af_heart","speed":1.0,"pause_media":false,"wake_lead_ms":0}', "")
    compare(findChild(panel, "omatalkPauseMediaToggle").checked, false)
    compare(findChild(panel, "omatalkWakeLeadSlider").value, 0)
    compare(findChild(panel, "omatalkWakeLeadLabel").text, "Off")
    findProc("config get --json").complete(
      0, '{"voice":"af_heart","speed":1.0,"pause_media":true,"wake_lead_ms":650}', "")
    compare(findChild(panel, "omatalkPauseMediaToggle").checked, true)
    compare(findChild(panel, "omatalkWakeLeadLabel").text, "650 ms")
  }

  function test_unload_toggle_on_writes_5_and_shows_the_slider_at_5() {
    var toggle = findChild(panel, "omatalkUnloadToggle")
    var controls = findChild(panel, "omatalkUnloadAfterControls")
    compare(toggle.label, "Free memory when idle")
    compare(toggle.checked, false)
    compare(controls.visible, false)

    toggle.clicked()
    compare(commandLine(findProc("config set unload_after_min")), launcherBin + " config set unload_after_min 5")
    compare(toggle.checked, true)
    compare(controls.visible, true)
    compare(findChild(panel, "omatalkUnloadAfterSlider").value, 5)
    compare(findChild(panel, "omatalkUnloadAfterLabel").text, "5 min")
  }

  function test_unload_toggle_off_writes_0_and_hides_the_slider() {
    var toggle = findChild(panel, "omatalkUnloadToggle")
    panel.unloadAfterMinutes = 17
    toggle.clicked()
    compare(commandLine(findProc("config set unload_after_min")), launcherBin + " config set unload_after_min 0")
    compare(toggle.checked, false)
    compare(findChild(panel, "omatalkUnloadAfterControls").visible, false)
  }

  function test_a_config_value_of_17_shows_the_toggle_on_at_17() {
    panel.refresh()
    findProc("config get --json").complete(0, '{"voice":"af_heart","speed":1.0,"unload_after_min":17}', "")
    compare(findChild(panel, "omatalkUnloadToggle").checked, true)
    compare(findChild(panel, "omatalkUnloadAfterControls").visible, true)
    compare(findChild(panel, "omatalkUnloadAfterSlider").value, 17)
    compare(findChild(panel, "omatalkUnloadAfterLabel").text, "17 min")
  }

  function test_a_config_value_of_0_shows_the_toggle_off() {
    panel.refresh()
    findProc("config get --json").complete(0, '{"voice":"af_heart","speed":1.0,"unload_after_min":0}', "")
    compare(findChild(panel, "omatalkUnloadToggle").checked, false)
    compare(findChild(panel, "omatalkUnloadAfterControls").visible, false)
  }

  function test_a_config_without_the_key_keeps_the_current_setting() {
    panel.refresh()
    findProc("config get --json").complete(0, '{"voice":"af_heart","speed":1.0,"unload_after_min":9}', "")
    panel.refresh()
    findProc("config get --json").complete(0, '{"voice":"af_heart","speed":1.0}', "")
    compare(findChild(panel, "omatalkUnloadToggle").checked, true)
    compare(findChild(panel, "omatalkUnloadAfterLabel").text, "9 min")
  }

  function test_dragging_the_unload_slider_writes_the_rounded_value() {
    panel.unloadAfterMinutes = 5
    var slider = findChild(panel, "omatalkUnloadAfterSlider")
    compare(slider.minimum, 1)
    compare(slider.maximum, 60)
    compare(slider.step, 1)
    slider.liveValue = 30.4
    compare(findChild(panel, "omatalkUnloadAfterLabel").text, "30 min")
    slider.released(30.4)
    compare(panel.unloadAfterMinutes, 30)
    compare(commandLine(findProc("config set unload_after_min")), launcherBin + " config set unload_after_min 30")
    slider.released(0.2)
    verify(commandLine(findProc("config set unload_after_min")).endsWith("unload_after_min 1"))
    slider.released(61)
    verify(commandLine(findProc("config set unload_after_min")).endsWith("unload_after_min 60"))
  }

  function test_a_failed_unload_save_shows_its_error() {
    findChild(panel, "omatalkUnloadToggle").clicked()
    findProc("config set unload_after_min").complete(1, "", "unknown key\n")
    compare(findChild(panel, "omatalkUnloadAfterError").text, "unknown key")
  }

  function test_hero_icon_is_the_injected_glyph() {
    panel.glyph = "G"
    compare(hero().iconItem.text, "G")
  }

  function test_status_line_follows_the_daemon_state() {
    compare(panel.statusLine, "Local TTS · F8 to speak")
    compare(hero().meta, panel.statusLine)

    panel.daemonState = "speaking"
    compare(hero().meta, "Speaking…")

    panel.daemonUnavailable = true
    compare(hero().meta, "Daemon not running")

    panel.daemonState = "idle"
    compare(hero().meta, "Daemon not running")

    panel.daemonUnavailable = false
    compare(hero().meta, "Local TTS · F8 to speak")
  }

  function test_help_lines_sit_under_their_controls() {
    compare(
      findChild(panel, "omatalkPauseMediaToggle").description,
      "Spotify, browsers and video pause, then resume when omatalk finishes.")
    compare(
      findChild(panel, "omatalkWakeLeadHelp").text,
      "Silence before speech so headphones don't clip the first word.")
  }

  function test_preview_button_speaks_the_selected_voice_without_saving() {
    var button = findChild(panel, "omatalkPreviewButton")
    verify(button !== null)
    compare(button.enabled, false)

    panel.voice = "bf_emma"
    compare(button.enabled, true)
    button.clicked()
    var speak = findProc("speak --voice")
    verify(speak.running)
    compare(
      commandLine(speak),
      launcherBin + " speak --voice bf_emma Hi, I'm emma. This is what I sound like."
    )
    compare(findProc("config set voice"), null)
  }

  function test_open_refreshes() {
    panel.opened = true
    verify(findProc("omatalk version").running)
  }
}
