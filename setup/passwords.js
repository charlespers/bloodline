// Fixed destination. Chrome alone handles the file.
chrome.tabs.update({ url: 'chrome://password-manager/settings' }).catch(() => {})
