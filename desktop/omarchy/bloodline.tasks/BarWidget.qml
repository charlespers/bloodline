import QtQuick
import Quickshell
import qs.Commons
import qs.Ui

// Dim while nothing waits. A click shows the questions.
BarWidget {
  id: root
  moduleName: "bloodline.tasks"
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  property var service: null
  readonly property int working: service ? service.working : 0
  readonly property int waiting: service ? service.waiting : 0

  // The service may be made after the bar.
  function find() { service = bar && bar.shell ? bar.shell.serviceFor(moduleName) : null }
  onBarChanged: find()
  Timer { interval: 500; repeat: true; running: !root.service; onTriggered: root.find() }

  Binding { target: root.service; property: "locked"; value: !!(root.bar && root.bar.sessionLocked); when: !!root.service }

  function counted(count, one, more) { return count + " " + (count === 1 ? one : more) }

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: "󰚩" + (root.waiting > 0 ? " " + root.waiting : root.working > 0 ? " " + root.working : "")
    active: root.waiting > 0
    dimmed: root.waiting === 0
    tooltipText: root.waiting === 0 && root.working === 0 ? "No agent is working"
      : (root.waiting > 0 ? root.counted(root.waiting, "question waits", "questions wait") + " for you\n" : "")
        + root.counted(root.working, "agent works", "agents work")
    onPressed: Quickshell.execDetached(["hyprctl", "dispatch", "hl.dsp.workspace.toggle_special(\"bloodline\")"])
  }
}
