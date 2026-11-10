package main

import (
	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/theme"
)

// Thin filled contours let Fyne tint the icons for dark, disabled and primary controls.
func launcherIcon(name, path string) fyne.Resource {
	return theme.NewThemedResource(fyne.NewStaticResource("launcher-"+name+".svg", []byte(
		`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="`+path+`"/></svg>`)))
}

var launcherIcons = map[fyne.ThemeIconName]fyne.Resource{
	theme.IconNameContentAdd:   launcherIcon("plus", `M11.2 4h1.6v7.2H20v1.6h-7.2V20h-1.6v-7.2H4v-1.6h7.2z`),
	theme.IconNameViewRefresh:  launcherIcon("refresh", `M19.6 4.6v5.8h-5.8V8.8h3.2a6.5 6.5 0 1 0 1.4 6.2l1.5.5A8.1 8.1 0 1 1 18 7.3V4.6z`),
	theme.IconNameDelete:       launcherIcon("trash", `M3.5 6h5V3.8h7V6h5v1.6H19l-.8 12.6H5.8L5 7.6H3.5zM6.6 7.6l.7 11h9.4l.7-11zM10 5.4V6h4v-.6zM9.4 10h1.5v6H9.4zm3.7 0h1.5v6h-1.5z`),
	theme.IconNameContentCopy:  launcherIcon("copy", `M8 8h13v13H8zM9.6 9.6v9.8h9.8V9.6zM3 3h13v3.4h-1.6V4.6H4.6v9.8h1.8V16H3z`),
	theme.IconNameContentUndo:  launcherIcon("undo", `M8.3 4.8 3 10l5.3 5.2 1.1-1.2-3.3-3.2H15a4 4 0 0 1 0 8h-3.2v1.6H15a5.6 5.6 0 0 0 0-11.2H6.1L9.4 6z`),
	theme.IconNameDocument:     launcherIcon("file", `M5 3h9l5 5v13H5zM6.6 4.6v14.8h10.8V9h-4.8V4.6zm7.6.7v2.1h2.1zM8.6 12h6.8v1.5H8.6zm0 3.4h6.8v1.5H8.6z`),
	theme.IconNameDocumentSave: launcherIcon("save", `M4 3h13.5L21 6.5V21H3V4a1 1 0 0 1 1-1zm.6 1.6v14.8H7v-7h10v7h2.4V7.2l-2.6-2.6H16v5H7v-5zm4 0V8h5.8V4.6zm0 9.4v5.4h6.8V14z`),
	theme.IconNameMediaPlay:    launcherIcon("play", `M6 3.8 21 12 6 20.2zm1.6 2.7v11l10.1-5.5z`),
	theme.IconNameFolderOpen:   launcherIcon("folder", `M3 5h7l2 2h9v12H3zM4.6 6.6v10.8h14.8V8.6h-8.1l-2-2z`),
	theme.IconNameCalendar:     launcherIcon("calendar", `M3.5 5h4V3h1.6v2h5.8V3h1.6v2h4v16h-17zM5.1 6.6v3h13.8v-3zM5.1 11.2v8.2h13.8v-8.2zm3.2 2.4h2v2h-2zm5.4 0h2v2h-2z`),
}

var taskGripIcon = launcherIcon("grip", `M8 3h3v3H8zm5 0h3v3h-3zM8 10.5h3v3H8zm5 0h3v3h-3zM8 18h3v3H8zm5 0h3v3h-3z`)
var workspaceIcon = launcherIcon("workspace", `M3 5h18v14H3zm1.6 1.6v10.8h14.8V6.6zM7 9h1.6v6H7zm4.2 2h5.8v1.6h-5.8zm0 3.2h4v1.6h-4z`)
