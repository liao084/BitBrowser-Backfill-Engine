package main

import (
	"fmt"
	"image/color"
	"math"
	"slices"
	"strconv"
	"strings"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/driver/desktop"
	"fyne.io/fyne/v2/layout"
	"fyne.io/fyne/v2/theme"
	"fyne.io/fyne/v2/widget"
)

type taskTable struct {
	widget.Table
	shiftClick bool
}

func (t *taskTable) MouseDown(e *desktop.MouseEvent) {
	t.shiftClick = e.Button == desktop.MouseButtonPrimary && e.Modifier&fyne.KeyModifierShift != 0
	t.Table.MouseDown(e)
}

func (t *taskTable) Tapped(e *fyne.PointEvent) {
	t.Table.Tapped(e)
	t.shiftClick = false
}

type taskCell struct {
	widget.BaseWidget
	label         *widget.Label
	background    *canvas.Rectangle
	before, after *canvas.Rectangle
	grip          *taskGrip
}

func (cell *taskCell) CreateRenderer() fyne.WidgetRenderer {
	content := container.NewBorder(cell.before, cell.after, cell.grip, nil, cell.label)
	return widget.NewSimpleRenderer(container.NewStack(cell.background, content))
}

type taskDrag struct {
	from, before int
}

type taskGrip struct {
	widget.BaseWidget
	ui   *launcherUI
	cell *taskCell
	row  int
}

func (g *taskGrip) CreateRenderer() fyne.WidgetRenderer {
	return widget.NewSimpleRenderer(inset(widget.NewIcon(taskGripIcon), 0, 6))
}

func (g *taskGrip) Dragged(e *fyne.DragEvent) {
	u := g.ui
	if len(u.model.Tasks) < 2 {
		return
	}
	if u.taskDrag == nil {
		u.taskDrag = &taskDrag{from: g.row, before: -1}
	}
	driver := u.application.Driver()
	pos := driver.AbsolutePositionForObject(u.table)
	size := u.table.Size()
	pointer := e.AbsolutePosition.Subtract(pos)
	before := -1
	if pointer.X >= 0 && pointer.X < size.Width && pointer.Y >= g.cell.Size().Height && pointer.Y < size.Height {
		cellY := driver.AbsolutePositionForObject(g.cell).Y
		pitch := g.cell.Size().Height + u.table.Theme().Size(theme.SizeNamePadding)
		offset := (e.AbsolutePosition.Y - cellY + pitch/2) / pitch
		before = min(len(u.model.Tasks), max(0, g.row+int(math.Floor(float64(offset)))))
	}
	if before != u.taskDrag.before {
		u.taskDrag.before = before
		u.table.Refresh()
	}
}

func (g *taskGrip) DragEnd() {
	u := g.ui
	drag := u.taskDrag
	u.taskDrag = nil
	if drag == nil {
		return
	}
	if drag.before < 0 || drag.before == drag.from || drag.before == drag.from+1 {
		u.table.Refresh()
		return
	}
	tasks := u.model.Tasks
	t := tasks[drag.from]
	tasks = slices.Delete(tasks, drag.from, drag.from+1)
	if drag.before > drag.from {
		drag.before--
	}
	u.model.Tasks = slices.Insert(tasks, drag.before, t)
	u.refreshTasks()
	u.status.SetText("任务已重新排序，保存配置后生效。")
}

func (u *launcherUI) taskEditor() *fyne.Container {
	form := container.New(fieldGridLayout{}, field("任务卡片 ID", u.entry("card", "1")))
	if u.config.Mode == "backfill" {
		if u.config.customChunkDays() {
			form.Add(field("区块天数 / 天", u.entry("chunk_days", "1")))
		} else {
			form.Add(layout.NewSpacer())
		}
		form.Add(field("开始日期", u.dateEntry("start")))
		form.Add(field("结束日期", u.dateEntry("end")))
	} else if u.config.dailyDateOffset() {
		form.Add(field("该任务日期偏移 / 天", u.entry("offset", "1")))
	}
	u.addTask = newOutlinedButton("新增任务", theme.ContentAddIcon(), func() { u.editTask(false) })
	u.updateTask = newOutlinedButton("更新选中", theme.ViewRefreshIcon(), func() { u.editTask(true) })
	u.deleteTask = newOutlinedButton("删除选中", theme.DeleteIcon(), u.deleteSelectedTasks)
	columns := 3
	if u.config.Mode == "backfill" {
		columns = 4
	}
	buttons := container.NewGridWithColumns(columns, u.addTask, u.updateTask, u.deleteTask)
	if u.config.Mode == "backfill" {
		u.copyTask = newOutlinedButton("复制到编辑区", theme.ContentCopyIcon(), func() {
			if u.selected < 0 || u.selected >= len(u.model.Tasks) {
				return
			}
			u.loadTask(u.model.Tasks[u.selected])
			u.selectTaskRow(-1, false)
			u.status.SetText("已复制到编辑区，修改后点击“新增任务”。")
		})
		buttons.Add(u.copyTask)
	}
	content := container.NewVBox(container.NewBorder(nil, nil, heading("任务编辑", theme.SizeNameSubHeadingText), u.editorState), form)
	if u.config.Mode == "backfill" {
		content.Add(u.latest)
	}
	content.Add(inset(buttons, 8, 0))
	u.syncTaskSelection()
	return content
}

func (u *launcherUI) buildTaskTable() {
	headers := []string{"卡片 ID", "开始日期", "结束日期", "区块天数"}
	if u.config.Mode == "daily" {
		headers = []string{"卡片 ID", "目标日期偏移"}
		if !u.config.dailyDateOffset() {
			headers[1] = "目标区间"
		}
	} else if !u.config.customChunkDays() {
		headers = headers[:3]
	}
	u.table = &taskTable{}
	u.table.ExtendBaseWidget(u.table)
	u.table.Length = func() (int, int) { return len(u.model.Tasks) + 1, len(headers) }
	u.table.CreateCell = func() fyne.CanvasObject {
		cell := &taskCell{label: widget.NewLabel(""), background: canvas.NewRectangle(color.Transparent)}
		cell.background.SetMinSize(fyne.NewSize(1, 34))
		cell.before, cell.after = canvas.NewRectangle(color.Transparent), canvas.NewRectangle(color.Transparent)
		cell.before.SetMinSize(fyne.NewSize(1, 2))
		cell.after.SetMinSize(fyne.NewSize(1, 1))
		cell.grip = &taskGrip{ui: u, cell: cell}
		cell.grip.ExtendBaseWidget(cell.grip)
		cell.ExtendBaseWidget(cell)
		return cell
	}
	u.table.UpdateCell = func(id widget.TableCellID, object fyne.CanvasObject) {
		cell := object.(*taskCell)
		label := cell.label
		row := id.Row - 1
		cell.grip.row = row
		cell.grip.Hide()
		if row >= 0 && id.Col == 0 {
			cell.grip.Show()
		}
		variant := u.application.Settings().ThemeVariant()
		palette := cell.Theme()
		cell.background.FillColor = color.Transparent
		cell.before.FillColor, cell.after.FillColor = color.Transparent, color.Transparent
		if row < 0 {
			cell.background.FillColor = palette.Color(theme.ColorNameHeaderBackground, variant)
		} else if u.selectionFrom >= 0 && row >= min(u.selectionFrom, u.selectionTo) && row <= max(u.selectionFrom, u.selectionTo) {
			cell.background.FillColor = palette.Color(theme.ColorNameSelection, variant)
		} else {
			cell.after.FillColor = palette.Color(theme.ColorNameSeparator, variant)
		}
		if row >= 0 && u.taskDrag != nil {
			if row == u.taskDrag.before {
				cell.before.FillColor = palette.Color(theme.ColorNamePrimary, variant)
			} else if row+1 == len(u.model.Tasks) && row+1 == u.taskDrag.before {
				cell.after.FillColor = palette.Color(theme.ColorNamePrimary, variant)
			}
		}
		cell.background.Refresh()
		cell.before.Refresh()
		cell.after.Refresh()
		label.TextStyle = fyne.TextStyle{Bold: id.Row == 0}
		if id.Row == 0 {
			label.SetText(headers[id.Col])
			return
		}
		if id.Row > len(u.model.Tasks) {
			label.SetText("")
			return
		}
		t := u.model.Tasks[id.Row-1]
		values := []string{strconv.Itoa(t.Card), t.Start, t.End, strconv.Itoa(t.ChunkDays)}
		if u.config.Mode == "daily" {
			offset := fmt.Sprintf("%d 天前", t.Offset)
			if t.Offset == 0 {
				offset = "当天"
			}
			if !u.config.dailyDateOffset() {
				offset = u.config.periodLabel()
			}
			values = []string{strconv.Itoa(t.Card), offset}
		}
		label.SetText(values[id.Col])
		cell.Refresh()
	}
	u.table.HideSeparators = true
	u.table.StickyRowCount = 1
	for index := range headers {
		width := float32(130)
		if u.config.Mode == "daily" {
			width = 250
		}
		u.table.SetColumnWidth(index, width)
	}
	u.table.OnSelected = func(id widget.TableCellID) {
		u.selectTaskRow(id.Row-1, u.table.shiftClick)
	}
}

func (u *launcherUI) selectTaskRow(row int, extend bool) {
	if row < 0 || row >= len(u.model.Tasks) {
		row = -1
	}
	if !extend || u.selectionFrom < 0 || row < 0 {
		u.selectionFrom = row
	}
	u.selectionTo = row
	u.selected = -1
	if row >= 0 && u.selectionFrom == row {
		u.selected = row
		u.loadTask(u.model.Tasks[row])
	}
	u.table.UnselectAll()
	u.table.Refresh()
	u.syncTaskSelection()
}

func (u *launcherUI) currentTask() (task, error) {
	card, err := strconv.Atoi(strings.TrimSpace(u.entries["card"].Text))
	if err != nil {
		return task{}, fmt.Errorf("任务卡片 ID 必须填写整数")
	}
	t, err := u.readTaskDates()
	if err != nil {
		return task{}, err
	}
	t.Card = card
	if u.config.Mode == "backfill" {
		t.ChunkDays = 1
		if u.config.Dimension == weekDimension {
			t.ChunkDays = 7
		}
		if u.config.customChunkDays() {
			t.ChunkDays, err = strconv.Atoi(strings.TrimSpace(u.entries["chunk_days"].Text))
			if err != nil {
				return task{}, fmt.Errorf("区块天数必须填写整数")
			}
		}
	}
	return t, validateTask(u.config.Mode, t)
}

func (u *launcherUI) readTaskDates() (task, error) {
	dates := task{}
	if u.config.dailyDateOffset() {
		offset, err := strconv.Atoi(strings.TrimSpace(u.entries["offset"].Text))
		if err != nil {
			return dates, fmt.Errorf("任务日期偏移必须填写整数")
		}
		dates.Offset = offset
	} else if u.config.Mode == "backfill" {
		dates.Start = strings.TrimSpace(u.entries["start"].Text)
		dates.End = strings.TrimSpace(u.entries["end"].Text)
		if u.latest.Checked {
			_, dates.End = u.config.completePeriod()
		}
	}
	return dates, nil
}

// 选区边界为左闭右开，正向与反向 Shift 点击使用同一批行。
func (u *launcherUI) taskSelection() (first, end int) {
	first, last := min(u.selectionFrom, u.selectionTo), max(u.selectionFrom, u.selectionTo)
	if first < 0 || last >= len(u.model.Tasks) {
		return 0, 0
	}
	return first, last + 1
}

func taskExists(mode string, tasks []task, candidate task, skip int) bool {
	for index, existing := range tasks {
		if index != skip && ((mode == "daily" && existing.Card == candidate.Card) || (mode == "backfill" && existing == candidate)) {
			return true
		}
	}
	return false
}

func (u *launcherUI) editTask(update bool) {
	if update {
		first, end := u.taskSelection()
		if end == first {
			return
		}
		if end-first > 1 {
			u.updateTaskDates(first, end)
			return
		}
	}
	t, err := u.currentTask()
	if err != nil {
		u.showError(err)
		return
	}
	skip := -1
	if update {
		skip = u.selected
	}
	if taskExists(u.config.Mode, u.model.Tasks, t, skip) {
		u.showError(fmt.Errorf("该任务已存在"))
		return
	}
	if update {
		u.model.Tasks[u.selected] = t
	} else {
		u.model.Tasks = append(u.model.Tasks, t)
	}
	u.refreshTasks()
	u.status.SetText("任务清单已更新，点击“保存配置”后写入客户目录。")
}

func (u *launcherUI) updateTaskDates(first, end int) {
	if u.config.Mode != "backfill" && !u.config.dailyDateOffset() {
		return
	}
	dates, err := u.readTaskDates()
	if err != nil {
		u.showError(err)
		return
	}
	next := slices.Clone(u.model.Tasks)
	for i := first; i < end; i++ {
		if u.config.Mode == "backfill" {
			next[i].Start, next[i].End = dates.Start, dates.End
		} else {
			next[i].Offset = dates.Offset
		}
		if err := validateTask(u.config.Mode, next[i]); err != nil {
			u.showError(err)
			return
		}
	}
	for i := first; i < end; i++ {
		if taskExists(u.config.Mode, next, next[i], i) {
			u.showError(fmt.Errorf("更新后卡片 %d 会出现重复任务，请调整选区或日期", next[i].Card))
			return
		}
	}
	u.model.Tasks = next
	u.table.Refresh()
	u.status.SetText(fmt.Sprintf("已更新 %d 条任务的日期，保存配置后生效。", end-first))
}

func (u *launcherUI) deleteSelectedTasks() {
	first, end := u.taskSelection()
	if first == end {
		return
	}
	u.removedTasks, u.removedIndex = slices.Clone(u.model.Tasks[first:end]), first
	u.model.Tasks = slices.Delete(u.model.Tasks, first, end)
	u.refreshTasks()
	u.status.SetText(fmt.Sprintf("已删除 %d 条任务，可撤销删除。", end-first))
}

func (u *launcherUI) loadTask(t task) {
	u.entries["card"].SetText(strconv.Itoa(t.Card))
	if u.config.dailyDateOffset() {
		u.entries["offset"].SetText(strconv.Itoa(t.Offset))
	} else if u.config.Mode == "backfill" {
		u.entries["start"].SetText(t.Start)
		u.entries["end"].SetText(t.End)
		_, end := u.config.completePeriod()
		u.latest.SetChecked(t.End == end)
		if u.config.customChunkDays() {
			u.entries["chunk_days"].SetText(strconv.Itoa(t.ChunkDays))
		}
	}
}

func (u *launcherUI) refreshTasks() {
	u.selected = -1
	u.selectionFrom, u.selectionTo = -1, -1
	u.taskDrag = nil
	u.table.UnselectAll()
	u.table.Refresh()
	u.count.SetText(fmt.Sprintf("%d 条任务", len(u.model.Tasks)))
	if len(u.model.Tasks) == 0 {
		u.table.Hide()
		u.emptyTasks.Show()
	} else {
		u.table.Show()
		u.emptyTasks.Hide()
	}
	if len(u.removedTasks) == 0 {
		u.undoDelete.Hide()
	} else {
		u.undoDelete.Show()
	}
	u.syncTaskSelection()
}

func (u *launcherUI) restoreTask() {
	if len(u.removedTasks) == 0 {
		return
	}
	for _, removed := range u.removedTasks {
		if taskExists(u.config.Mode, u.model.Tasks, removed, -1) {
			u.showError(fmt.Errorf("该任务已存在，无需重复恢复"))
			return
		}
	}
	index := min(u.removedIndex, len(u.model.Tasks))
	u.model.Tasks = slices.Insert(u.model.Tasks, index, u.removedTasks...)
	u.removedTasks = nil
	u.refreshTasks()
	u.status.SetText("已撤销删除，点击“保存配置”后写入客户目录。")
}

func (u *launcherUI) syncTaskSelection() {
	first, end := u.taskSelection()
	count := end - first
	batch := count > 1
	setEnabled(u.addTask, !batch)
	setEnabled(u.updateTask, count == 1 || (batch && (u.config.Mode == "backfill" || u.config.dailyDateOffset())))
	setEnabled(u.deleteTask, count > 0)
	if u.copyTask != nil {
		setEnabled(u.copyTask, count == 1)
	}
	setEnabled(u.entries["card"], !batch)
	if entry := u.entries["chunk_days"]; entry != nil {
		setEnabled(entry, !batch)
	}
	if count == 1 {
		u.editorState.SetText(fmt.Sprintf("正在编辑任务 %d", u.model.Tasks[first].Card))
	} else if batch {
		u.editorState.SetText(fmt.Sprintf("已选择 %d 条任务", count))
	} else {
		u.editorState.SetText("新任务")
	}
}

func setEnabled(widget fyne.Disableable, enabled bool) {
	if enabled {
		widget.Enable()
	} else {
		widget.Disable()
	}
}
