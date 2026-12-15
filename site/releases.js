export const version = "1.0.0";
const base = "https://github.com/ultimatevegance/jetfetch/releases";
export const release = base + "/tag/v" + version;
export const asset = file => base + "/download/v" + version + "/" + file;

export const platforms = {
  mac: {
    title: "macTitle",
    primary: ["macDownload", "JetFetch-macOS-universal.dmg"],
    alternate: ["macAlternate", "JetFetch-macOS-universal.zip"],
  },
  win: {
    title: "winTitle",
    primary: ["winDownload", "JetFetch-Windows-x64-Setup.exe"],
    alternate: ["winAlternate", "JetFetch-Windows-x64-Portable.zip"],
  },
  linux: {
    title: "linuxTitle",
    primary: ["linuxDownload", "JetFetch-Linux-amd64.deb"],
    alternate: ["linuxAlternate", "JetFetch-Linux-x86_64.tar.gz"],
  },
};
