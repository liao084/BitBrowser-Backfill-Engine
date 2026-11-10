package main

import (
	"runtime"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/dialog"
	"fyne.io/fyne/v2/layout"
	"fyne.io/fyne/v2/theme"
	"fyne.io/fyne/v2/widget"
)

const launcherWidth, launcherHeight = 1080, 900

type launcherRoute struct {
	mode, dimension string
}

// 每个入口缓存独立的表单与任务。
type launcherShell struct {
	application fyne.App
	window      fyne.Window
	roots       map[string]string
	views       map[launcherRoute]*launcherUI
	buttons     map[string]*widget.Button
	dimensions  map[string]*widget.Button
	body        *fyne.Container
	current     launcherRoute
}

func newLauncherShell(application fyne.App, mode, root string) (*launcherShell, error) {
	roots, err := deploymentRoots(mode, root)
	if err != nil {
		return nil, err
	}
	initial := launcherRoute{mode: mode, dimension: dayDimension}
	s := &launcherShell{application: application, window: application.NewWindow("采集任务配置"), roots: roots, views: map[launcherRoute]*launcherUI{}, buttons: map[string]*widget.Button{}, dimensions: map[string]*widget.Button{}, body: container.NewStack(), current: initial}
	for _, name := range []string{"daily", "backfill"} {
		label := "日常采集"
		if name == "backfill" {
			label = "历史补采"
		}
		s.buttons[name] = widget.NewButton(label, func() {
			if err := s.selectRoute(launcherRoute{name, s.current.dimension}); err != nil {
				dialog.ShowError(err, s.window)
			}
		})
	}
	for i, dimension := range []string{dayDimension, weekDimension, monthDimension} {
		s.dimensions[dimension] = widget.NewButton([]string{"日度", "周度", "月度"}[i], func() {
			if err := s.selectRoute(launcherRoute{s.current.mode, dimension}); err != nil {
				dialog.ShowError(err, s.window)
			}
		})
	}
	caption := "客户配置与任务管理"
	if runtime.GOOS != "windows" {
		caption = "Mac 配置审计版"
	}
	navGroup := func(label string, buttons ...fyne.CanvasObject) fyne.CanvasObject {
		group := panel(inset(container.NewGridWithColumns(len(buttons), buttons...), 3, 3), theme.ColorNameInputBackground)
		return container.NewVBox(helperText(label), container.NewThemeOverride(group, navigationTheme{application.Settings().Theme()}))
	}
	modes := navGroup("采集类型", s.buttons["daily"], s.buttons["backfill"])
	periods := navGroup("日期维度", s.dimensions[dayDimension], s.dimensions[weekDimension], s.dimensions[monthDimension])
	navigation := container.New(layout.NewCustomPaddedHBoxLayout(16), modes, periods)
	mark := panel(inset(widget.NewIcon(workspaceIcon), 9, 9), theme.ColorNameHeaderBackground)
	brand := container.New(layout.NewCustomPaddedHBoxLayout(10), container.NewCenter(mark), container.NewVBox(heading("采集任务配置", theme.SizeNameHeadingText), helperText(caption)))
	header := container.NewBorder(nil, nil, brand, navigation)
	s.window.SetContent(container.NewBorder(container.NewVBox(inset(header, 12, 20), widget.NewSeparator()), nil, nil, nil, s.body))
	s.window.Resize(fyne.NewSize(launcherWidth, launcherHeight))
	if err := s.selectRoute(initial); err != nil {
		// 初始模式缺配置时仍允许切换到另一模式，或补好文件后重新加载。
		retry := widget.NewButton("重新加载配置", func() {
			if err := s.selectRoute(initial); err != nil {
				dialog.ShowError(err, s.window)
			}
		})
		s.body.Add(inset(container.NewVBox(heading("未能加载配置", theme.SizeNameSubHeadingText), wrappedLabel(err.Error()), retry), 24, 24))
	}
	return s, nil
}

func (s *launcherShell) selectRoute(route launcherRoute) error {
	view := s.views[route]
	if view == nil {
		config, err := loadConfig(route.mode, s.roots[route.mode], route.dimension)
		if err != nil {
			return err
		}
		view, err = newModeUI(s.application, s.window, config)
		if err != nil {
			return err
		}
		s.views[route] = view
	}
	s.current = route
	s.body.Objects = []fyne.CanvasObject{view.content}
	s.body.Refresh()
	for name, button := range s.buttons {
		button.Importance = widget.LowImportance
		if name == route.mode {
			button.Importance = widget.HighImportance
		}
		button.Refresh()
	}
	for dimension, button := range s.dimensions {
		button.Importance = widget.LowImportance
		if dimension == route.dimension {
			button.Importance = widget.HighImportance
		}
		button.Refresh()
	}
	return nil
}
