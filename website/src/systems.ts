// Where RobotRun is checked, and where testers help. "Every release" is what the
// release workflows install and use: packaging/verify/linux-packages.sh and the
// macOS jobs.
export const SYSTEMS = [
  { name: "Recent macOS", gui: "every", tui: "every" },
  { name: "Rocky Linux 9", gui: "every", tui: "every" },
  { name: "Debian 12", gui: "every", tui: "every" },
  { name: "Fedora", gui: "every", tui: "wanted" },
  { name: "openSUSE Tumbleweed", gui: "every", tui: "wanted" },
  { name: "Older macOS, from version 11", gui: "wanted", tui: "wanted" },
  { name: "RHEL and Alma 9 and 10", gui: "wanted", tui: "wanted" },
  { name: "Ubuntu 22.04 and later", gui: "wanted", tui: "wanted" },
  { name: "Arch and other Linux systems", gui: "wanted", tui: "wanted" },
];
