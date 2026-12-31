import QtQuick
import Quickshell.Io

// One for all screens. The program sleeps until something changes, and then writes one line.
Item {
  id: root
  property int working: 0
  property int waiting: 0
  property bool quiet: false
  property bool locked: false
  property int retryDelay: 200

  function tell() { if (feed.running) feed.write(JSON.stringify({ locked: root.locked }) + "\n") }
  onLockedChanged: tell()

  Process {
    id: feed
    command: ["PROGRAM", "bar"]
    running: true
    stdinEnabled: true
    stdout: SplitParser {
      onRead: function(line) {
        try {
          var now = JSON.parse(line)
          root.working = now.working
          root.waiting = now.waiting
          root.quiet = now.quiet
          root.retryDelay = 200
        } catch (e) {}
      }
    }
    onStarted: root.tell()
    onExited: again.start()
  }
  Timer {
    id: again
    interval: root.retryDelay
    onTriggered: {
      root.retryDelay = Math.min(10000, root.retryDelay * 2)
      feed.running = true
    }
  }
}
