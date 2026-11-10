package main

import (
	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/layout"
	"fyne.io/fyne/v2/theme"
	"fyne.io/fyne/v2/widget"
	"image/color"
)

func inset(object fyne.CanvasObject, vertical, horizontal float32) *fyne.Container {
	return container.New(layout.NewCustomPaddedLayout(vertical, vertical, horizontal, horizontal), object)
}

func heading(text string, size fyne.ThemeSizeName) *widget.RichText {
	return widget.NewRichText(&widget.TextSegment{Text: text, Style: widget.RichTextStyle{SizeName: size, ColorName: theme.ColorNameForeground, TextStyle: fyne.TextStyle{Bold: true}}})
}

func helperText(text string) *widget.RichText {
	label := widget.NewRichText(&widget.TextSegment{Text: text, Style: widget.RichTextStyle{SizeName: theme.SizeNameCaptionText, ColorName: theme.ColorNamePlaceHolder}})
	label.Wrapping = fyne.TextWrapWord
	return label
}

func field(label string, control fyne.CanvasObject) fyne.CanvasObject {
	if _, ok := control.(*widget.Select); ok {
		control = panel(inset(control, 1, 1), theme.ColorNameInputBackground)
	}
	return container.New(layout.NewCustomPaddedVBoxLayout(5), helperText(label), control)
}

func section(title string, content fyne.CanvasObject) fyne.CanvasObject {
	return inset(container.New(layout.NewCustomPaddedVBoxLayout(10), heading(title, theme.SizeNameSubHeadingText), content), 10, 0)
}

const fieldGap = 12

type fieldGridLayout struct{}

func (fieldGridLayout) MinSize(objects []fyne.CanvasObject) fyne.Size {
	var width, height float32
	for i := 0; i < len(objects); i += 2 {
		row := objects[i].MinSize()
		width = max(width, row.Width)
		if i+1 < len(objects) {
			other := objects[i+1].MinSize()
			width = max(width, other.Width)
			row.Height = max(row.Height, other.Height)
		}
		if i > 0 {
			height += fieldGap
		}
		height += row.Height
	}
	return fyne.NewSize(width*2+fieldGap, height)
}

func (fieldGridLayout) Layout(objects []fyne.CanvasObject, size fyne.Size) {
	width := (size.Width - fieldGap) / 2
	var y float32
	for i := 0; i < len(objects); i += 2 {
		height := objects[i].MinSize().Height
		if i+1 < len(objects) {
			height = max(height, objects[i+1].MinSize().Height)
		}
		for col := 0; col < 2 && i+col < len(objects); col++ {
			objects[i+col].Move(fyne.NewPos(float32(col)*(width+fieldGap), y))
			objects[i+col].Resize(fyne.NewSize(width, height))
		}
		y += height + fieldGap
	}
}

// 面板背景在主题切换时更新，内部不再叠放带阴影的卡片。
type themePanel struct {
	widget.BaseWidget
	content fyne.CanvasObject
	role    fyne.ThemeColorName
}

func panel(content fyne.CanvasObject, role fyne.ThemeColorName) fyne.CanvasObject {
	p := &themePanel{content: content, role: role}
	p.ExtendBaseWidget(p)
	return p
}

func (p *themePanel) CreateRenderer() fyne.WidgetRenderer {
	background := canvas.NewRectangle(color.Transparent)
	background.CornerRadius = 10
	background.StrokeWidth = 1
	p.styleSurface(background)
	return &panelRenderer{WidgetRenderer: widget.NewSimpleRenderer(container.NewStack(background, p.content)), panel: p, background: background}
}

func (p *themePanel) styleSurface(background *canvas.Rectangle) {
	variant := fyne.CurrentApp().Settings().ThemeVariant()
	background.FillColor = p.Theme().Color(p.role, variant)
	background.StrokeColor = p.Theme().Color(theme.ColorNameSeparator, variant)
}

// Navigation selection has a quiet fill so the primary action stays visually distinct.
type navigationTheme struct{ fyne.Theme }

func (t navigationTheme) Color(name fyne.ThemeColorName, variant fyne.ThemeVariant) color.Color {
	switch name {
	case theme.ColorNamePrimary:
		name = theme.ColorNameSelection
	case theme.ColorNameForegroundOnPrimary:
		name = theme.ColorNameForeground
	}
	return t.Theme.Color(name, variant)
}

type panelRenderer struct {
	fyne.WidgetRenderer
	panel      *themePanel
	background *canvas.Rectangle
}

type taskTableLayout struct {
	table   *taskTable
	columns int
	width   float32
}

func (l *taskTableLayout) MinSize([]fyne.CanvasObject) fyne.Size {
	return fyne.NewSize(320, 160)
}

func (l *taskTableLayout) Layout(_ []fyne.CanvasObject, size fyne.Size) {
	if l.width != size.Width {
		l.width = size.Width
		available := max(float32(0), size.Width-12)
		weights := []float32{.24, .28, .28, .20}
		switch l.columns {
		case 2:
			weights = []float32{.40, .60}
		case 3:
			weights = []float32{.26, .37, .37}
		}
		for col, weight := range weights {
			l.table.SetColumnWidth(col, available*weight)
		}
	}
	l.table.Move(fyne.NewPos(0, 0))
	l.table.Resize(size)
}

func (r *panelRenderer) Refresh() {
	r.panel.styleSurface(r.background)
	r.WidgetRenderer.Refresh()
}
