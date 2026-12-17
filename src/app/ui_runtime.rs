use crate::formats::pivot_cache::{Aggregate, DisplayMode};
use crate::model::{Kind, SlidePrintColor};
use crate::slides::Handout;
use crate::ui_abi::ToolbarIcon;
use crate::ui_abi::{ChartDisplayUnitControl, ChartSourceControl, ChartSourceKind};
use crate::ui_abi::{
    ClipboardButton, DATA_GROUP_SEPARATOR, DataControl, DataGroup, DataSection, FileCommand,
    FileGroup, HeaderItem, NEXT_ENABLED, PREVIOUS_ENABLED, PrintButton, PrintField, PrintGroup,
    PrintToggle, RIBBON_CONTROL_ENABLED, RIBBON_ICON_CAPACITY, SearchControl, ViewButton, ViewGroup,
};
use crate::ui_abi::{DimensionCommand, GRID_AXIS_CAPACITY};
use crate::ui_abi::{GridPointerAction, GridPointerEvent, GridTarget};
use crate::ui_abi::{HomeFormat, HomeFormatGroup, SectionGroup};
use crate::ui_abi::{ItemStructureButton, PrintTarget, SlideHandoutButton, SlidePrintTarget};
use crate::ui_abi::{MOD_COMMAND, MOD_CONTROL, MOD_SHIFT, Shortcut};
use crate::ui_abi::{PreviewLabel, PreviewScroll};
use crate::ui_abi::{SheetRubyControl, TrendlineControl};
use crate::ui_abi::{WORD_DECORATION_ENABLED, WordDecoration, WordRubyControl};
use crate::ui_abi::{
    WORKSPACE_FILES, WORKSPACE_NOTES, WORKSPACE_NOTES_EDITABLE, WORKSPACE_PREVIEW, WorkspacePane,
};
use std::cell::RefCell;
use std::sync::OnceLock;
use wasmi::{Engine, Linker, Memory, Module, Store, TypedFunc};

type GridWheelArgs = (f32, f32, f32, f32, i32, i32, i32, f32);

type GridBreakInput = (u32, i32, f32, f32, f32, u32, u64);
type GridDrawingHitInput = (f32, f32, f32, f32, f32, f32, f32, f32, f32, f32);
type GridDrawingRectInput = (f32, f32, f32, f32, f32, f32, f32, f32, f32, i32);

struct UiRuntime {
    name_control_state: TypedFunc<(u32, u32), u32>,
    name_control_spec: TypedFunc<(u32, u32), u64>,
    store: Store<()>,
    visibility: TypedFunc<(i32, i32), i32>,
    active_tab: TypedFunc<(i32, u32, i32), i32>,
    tab_appearance: TypedFunc<(i32, i32), u64>,
    tab_order: TypedFunc<u32, u64>,
    tab_actions: TypedFunc<(i32, i32, i32, i32), u32>,
    tab_text: TypedFunc<(i32, i32), u64>,
    tab_metrics: TypedFunc<i32, u64>,
    #[cfg(test)]
    tab_icon: TypedFunc<i32, u64>,
    tab_viewport: TypedFunc<(u32, f32), u32>,
    tab_page: TypedFunc<(u32, f32, f32, f32, i32), f32>,
    command_page: TypedFunc<(f32, f32, f32, f32), f32>,
    ribbon_wheel: TypedFunc<(f32, f32, f32, f32, f32, i32, f32), f32>,
    tab_reveal: TypedFunc<(u32, u32, f32, f32, f32), f32>,
    range_reveal: TypedFunc<(f32, f32, f32, f32, f32), f32>,
    ribbon_strip: RibbonStrip,
    collapsed: TypedFunc<(i32, i32), i32>,
    command_layout: TypedFunc<(i32, i32, i32), u64>,
    ribbon_regions: TypedFunc<(i32, i32, i32, f32, i32), u32>,
    header: TypedFunc<(i32, i32, i32, i32), u64>,
    header_text: TypedFunc<(i32, i32), u64>,
    header_metrics: TypedFunc<i32, u64>,
    #[cfg(test)]
    header_icon: TypedFunc<i32, u64>,
    header_raster: TypedFunc<i32, u64>,
    tab_raster: TypedFunc<(i32, i32), u64>,
    ribbon_icon_raster: TypedFunc<u32, u64>,
    toolbar_icon_raster: TypedFunc<u32, u64>,
    ribbon_icon_input_buffer: usize,
    memory: Memory,
    file: TypedFunc<(i32, i32), u64>,
    file_commands: TypedFunc<(i32, i32), u64>,
    file_activate: TypedFunc<(i32, i32), i32>,
    file_path_submit: TypedFunc<i32, i32>,
    file_text: TypedFunc<i32, u64>,
    file_metrics: TypedFunc<i32, u64>,
    file_icon: TypedFunc<i32, u64>,
    word_decorations: TypedFunc<(i32, i32, i32), u64>,
    word_decoration_text: TypedFunc<i32, u64>,
    home_number_format: TypedFunc<(u32, i32), u64>,
    sheet_home_format_state: TypedFunc<(u32, u32, u32), u32>,
    sheet_home_format_spec: TypedFunc<u32, u64>,
    cell_layout_picker_spec: TypedFunc<(u32, u32), u64>,
    cell_layout_rotation_degrees: TypedFunc<u32, i32>,
    sheet_dimension_spec: TypedFunc<u32, u64>,
    sheet_dimension_state: TypedFunc<(u32, u32, u32), u32>,
    cell_appearance_order: TypedFunc<(), u64>,
    cell_appearance_label: TypedFunc<u32, u64>,
    cell_underline_label: TypedFunc<u32, u64>,
    cell_color_swatch: TypedFunc<(u32, i32, i32), u64>,
    home_formats: TypedFunc<(i32, i32), u64>,
    home_format_states: TypedFunc<(i32, u32, u32, u32), u64>,
    ruby_controls: TypedFunc<(i32, i32, i32, i32, i32, i32), u32>,
    word_ruby_spec: TypedFunc<(u32, u32, i32), u64>,
    word_ruby_alignments: TypedFunc<u32, u64>,
    word_paragraph_direction: TypedFunc<(u32, u32), u64>,
    sheet_ruby_controls: TypedFunc<u32, u64>,
    ruby_positions_buffer: usize,
    ruby_neighbor: TypedFunc<(u32, u64, i32, u64), u64>,
    sheet_ruby_spec: TypedFunc<(u32, u32), u64>,
    chart_trendline_controls: TypedFunc<(u32, u32), u32>,
    chart_trendline_spec: TypedFunc<(u32, u32), u64>,
    chart_display_unit_rows: TypedFunc<(u32, u32, u32, u32), u32>,
    chart_display_unit_spec: TypedFunc<(u32, u32), u64>,
    chart_source_spec: TypedFunc<(u32, u32), u64>,
    chart_source_plan: TypedFunc<(u32, i32, i32), u32>,
    home_font_search_spec: TypedFunc<u32, u64>,
    chart_gradient_spec: TypedFunc<(u32, u32), u64>,
    chart_bubble_spec: TypedFunc<(u32, u32), u64>,
    chart_bubble_states: TypedFunc<(u32, u32, u32), u32>,
    chart_scatter_spec: TypedFunc<(u32, u32), u64>,
    chart_filled_point_spec: TypedFunc<(u32, u32, u32), u64>,
    chart_axis_label_spec: TypedFunc<(u32, u32), u64>,
    word_insert_states: TypedFunc<(i32, i32, u32), u64>,
    word_insert_label: TypedFunc<(u32, i32), u64>,
    word_table_panel_rows: TypedFunc<(u32, u32, u32, u32), u64>,
    word_table_panel_spec: TypedFunc<u32, u64>,
    home_format_text: TypedFunc<i32, u64>,
    home_format_metrics: TypedFunc<i32, u64>,
    home_format_icon: TypedFunc<i32, u64>,
    word_decoration_metrics: TypedFunc<i32, u64>,
    word_decoration_icon: TypedFunc<i32, u64>,
    word_decoration_option_label: TypedFunc<(i32, u32), u64>,
    word_decoration_option_value: TypedFunc<(i32, u32), u64>,
    print: TypedFunc<(i32, i32, i32), u64>,
    print_group: TypedFunc<(u32, u32), u64>,
    print_button: TypedFunc<(u32, u32), u64>,
    print_button_states: TypedFunc<(i32, i32, f32, i32, i32, u32), u64>,
    print_field: TypedFunc<(u32, u32), u64>,
    print_toggle: TypedFunc<(u32, u32), u64>,
    chart_print_size_plan: TypedFunc<(u32, i32), u32>,
    embedded_chart_print_ribbon: TypedFunc<(i32, u32, u32), u64>,
    print_item: TypedFunc<(u32, u32), u64>,
    print_target_options: TypedFunc<(i32, i32, u32), u32>,
    print_target_label: TypedFunc<u32, u64>,
    file_print_label: TypedFunc<u32, u64>,
    slide_print_target_options: TypedFunc<i32, u32>,
    slide_print_target_label: TypedFunc<u32, u64>,
    view_button: TypedFunc<(u32, u32), u64>,
    view_commands: TypedFunc<(u32, u32, u32, u32), u64>,
    view_groups: TypedFunc<(u32, u32), u64>,
    search: TypedFunc<(i32, i32, i32), u64>,
    search_button: TypedFunc<(u32, u32), u64>,
    clipboard_commands: TypedFunc<u32, u64>,
    clipboard_button: TypedFunc<(u32, u32), u64>,
    slide_structure_commands: TypedFunc<(u32, u32, u32), u64>,
    slide_structure_button: TypedFunc<(u32, u32), u64>,
    sheet_structure_commands: TypedFunc<u32, u32>,
    sheet_tab_menu: TypedFunc<u32, u64>,
    sheet_tab_menu_rows: TypedFunc<u32, u32>,
    sheet_tab_menu_axis: TypedFunc<(f32, f32, f32, i32), u64>,
    sheet_tab_menu_open: TypedFunc<(i32, i32, i32), u32>,
    sheet_tab_drag_started: TypedFunc<(f32, f32), i32>,
    sheet_tab_edge_scroll: TypedFunc<(f32, f32, f32, f32), f32>,
    sheet_tab_drop_target: TypedFunc<(u32, u32, f32, f32, f32, f32), u64>,
    sheet_structure_button: TypedFunc<(u32, u32), u64>,
    sheet_tab_style: TypedFunc<u32, u64>,
    slide_option_prefix: TypedFunc<(u64, u32), u64>,
    slide_picker: TypedFunc<u32, u64>,
    slide_picker_select: TypedFunc<(u64, u64), u64>,
    slide_handout_commands: TypedFunc<u32, u64>,
    slide_handout_button: TypedFunc<(u32, u32), u64>,
    slide_handout_options: TypedFunc<u32, u64>,
    pivot_value_option: TypedFunc<(u32, u32, u32), u64>,
    slide_handout_option_label: TypedFunc<(u32, u32), u64>,
    data_controls: TypedFunc<(i32, i32, i32), u64>,
    data_group_plan: TypedFunc<(u32, u32), u64>,
    data_group_label: TypedFunc<u32, u64>,
    data_group_metrics: [u32; 4],
    data_button: TypedFunc<(u32, u32), u64>,
    pivot_print_button_state: TypedFunc<(i32, i32), u32>,
    dimension_groups: TypedFunc<(), u64>,
    dimension_enabled: TypedFunc<(i32, u32, u32), u32>,
    dimension_button: TypedFunc<(u32, u32), u64>,
    sections: TypedFunc<(i32, i32), u64>,
    workspace: TypedFunc<(i32, i32), u64>,
    workspace_accessories: TypedFunc<(i32, u32), u32>,
    workspace_regions: TypedFunc<(u32, i32, i32), u32>,
    close_confirmation: TypedFunc<u32, u64>,
    close_confirmation_layout: TypedFunc<(), u64>,
    print_warning_panel: TypedFunc<u32, u64>,
    slide_workspace_layout: TypedFunc<(u32, u32, u32), u64>,
    slide_edit_preview: TypedFunc<(f32, f32), u32>,
    slide_notes_portions: TypedFunc<(), u32>,
    slide_notes_image_size: TypedFunc<(u32, u32, f32, f32), u64>,
    slide_workspace_label: TypedFunc<u32, u64>,
    grid_axis: TypedFunc<(u32, f32, f32, f32, i32, f32), u64>,
    grid_axis_buffer: usize,
    grid_drag_heading: TypedFunc<(u32, f32, u64, i32), u64>,
    grid_heading_region: TypedFunc<(f32, f32, f32, f32, f32, f32, f32, f32), u32>,
    grid_resize_boundary: TypedFunc<(u32, f32, f32, f32, i32, u64), u64>,
    grid_heading_drag_actions: TypedFunc<(u32, u32, i32, i32), u32>,
    grid_break_axis_buffer: usize,
    grid_break_boundary: TypedFunc<GridBreakInput, u64>,
    grid_outline_button: TypedFunc<(i32, f32, f32, f32, u32, u32, f32, f32), u64>,
    grid_drawing_hit: TypedFunc<GridDrawingHitInput, u32>,
    grid_drawing_rect: TypedFunc<GridDrawingRectInput, u64>,
    grid_inline_editor: TypedFunc<(f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, i32), u64>,
    grid_inline_font: TypedFunc<(f32, f32), u64>,
    grid_inline_colors: TypedFunc<(u32, u32, u32), u64>,
    grid_inline_alignment: TypedFunc<(u32, u32, i32), u32>,
    grid_pointer: TypedFunc<(i32, i32, i32), u32>,
    grid_cell_release: TypedFunc<(i32, i32), u32>,
    grid_heading_geometry: TypedFunc<(u32, i32, i32, i32), u32>,
    grid_cell_drag_update: TypedFunc<(i32, i32), u32>,
    grid_cell_click_matches: TypedFunc<(f32, f32, u64, i32), i32>,
    grid_commit_navigation: TypedFunc<(u32, i32, i32, i32), u32>,
    grid_neighbor_span: TypedFunc<(u32, u32, u32, i32), u64>,
    grid_reveal_axis: TypedFunc<(u32, u32, u32, f32, f64, f64), u32>,
    grid_fill_range: TypedFunc<(u32, u32, u32, u32, u32, u32), u64>,
    grid_fill_handle: TypedFunc<(f32, f32, f32, f32, f32), u64>,
    formula_ruby_preview: TypedFunc<(i32, i32, i32, i32), u64>,
    formula_bar_label: TypedFunc<(u32, i32), u64>,
    grid_fill_handle_hit: TypedFunc<(f32, f32, f32, f32, f32, f32, f32, i32), i32>,
    grid_dimension_resize: TypedFunc<(f32, f32, f32, f32, f32, i32), u64>,
    grid_handle_release: TypedFunc<(i32, i32, i32), u32>,
    grid_context_commands: TypedFunc<(i32, i32, i32, i32, i32), u64>,
    grid_context_label: TypedFunc<(u32, i32, i32), u64>,
    grid_context_vertical_bounds: TypedFunc<(f32, f32, f32, f32), u64>,
    grid_context_horizontal_bounds: TypedFunc<(f32, f32, f32), u64>,
    grid_context_style: TypedFunc<(), u64>,
    sheet_fill_picker: TypedFunc<u32, u64>,
    grid_context_open_allowed: TypedFunc<(i32, i32, i32, i32), i32>,
    grid_context_selection_actions: TypedFunc<(u32, u32, u32, u32, u32, u32, i32, i32), u32>,
    grid_context_reveal_offset: TypedFunc<(u32, f32, f32, f32), f32>,
    grid_context_key_item: TypedFunc<(u32, u32, i32, u32), i32>,
    grid_wheel_columns: TypedFunc<(i32, f32, f32, f32, f32), i32>,
    grid_wheel_axes: TypedFunc<GridWheelArgs, u64>,
    grid_break_drag_scroll: TypedFunc<(f32, f32, f32, f32, i32), i32>,
    grid_break_drag_target_allowed: TypedFunc<(f32, f32, f32, f32, i32), i32>,
    grid_break_drop: TypedFunc<(u32, u32, i32, i32, i32), u32>,
    grid_page_label_center: TypedFunc<(f32, f32, f32, f32, f32), u64>,
    grid_page_label_hit: TypedFunc<(f32, f32, f32, f32, f32), i32>,
    grid_break_hits: TypedFunc<(u32, f32, f32, u64), u64>,
    grid_break_hits_buffer: usize,
    grid_held_selection_step: TypedFunc<(i32, u32, i32), i32>,
    grid_drag_edge: TypedFunc<(f32, f32, f32, i32), u64>,
    grid_frozen_drag_step: TypedFunc<(i32, u32, u32, f32, f32, f32), i32>,
    grid_edge_scroll_progress: TypedFunc<(i32, i32, i32, i32, u64, u64), u64>,
    grid_clamp_drag_point: TypedFunc<(f32, f32, f32, f32, f32, f32), u64>,
    grid_address_width: TypedFunc<u32, u32>,
    sheet_scroll_thumb: TypedFunc<(u32, u32, f32, i32), u64>,
    sheet_scroll_track: TypedFunc<(f32, f32, f32, i32), i32>,
    sheet_scroll_seek: TypedFunc<(f32, f32, f32, u32, i32), u32>,
    shortcut: TypedFunc<(u32, u32), u32>,
    word_outline_label: TypedFunc<u32, u64>,
    word_shortcut: TypedFunc<u32, u32>,
    show_target: TypedFunc<(u32, u32, u32), u32>,
    preview_page: TypedFunc<(u64, u64, i32), u64>,
    preview_page_from_text: TypedFunc<(u32, u64), u64>,
    preview_wheel: TypedFunc<(f32, f32, f32, i32, u32, i32), u64>,
    preview_page_input_buffer: usize,
    preview_layout: TypedFunc<(f32, f32, f32, f32, u32), u64>,
    chart_sheet_layout: TypedFunc<(f32, f32, f32, f32, f32, f32), u64>,
    preview_toolbar: TypedFunc<(i32, u32), u64>,
    preview_compact_widths: TypedFunc<(), u64>,
    preview_output_state: TypedFunc<(u32, u32), u32>,
    preview_label: TypedFunc<(i32, u32), u64>,
    preview_zoom_options: TypedFunc<(), u64>,
    preview_zoom_step: TypedFunc<(u32, f32, i32), u32>,
    ui_scale_step: TypedFunc<(i32, i32), u32>,
}

impl UiRuntime {
    fn ribbon_button(&mut self, label: u64, metrics: u64, icon: u64) -> RibbonButton {
        let label = self.text(label);
        let [width, height, icon_size, text_size, top, side, _, _] = metrics.to_le_bytes();
        let (icon, remainder) = self.bytes(icon).as_chunks();
        assert!(
            !icon.is_empty() && icon.len() <= RIBBON_ICON_CAPACITY && remainder.is_empty(),
            "complete ribbon icon commands"
        );
        let icon = icon.to_vec();
        let raster = self.rasterize_ribbon_icon(&icon);
        RibbonButton {
            label,
            width: width.into(),
            height: height.into(),
            icon_size: icon_size.into(),
            text_size: text_size.into(),
            padding: [top.into(), side.into()],
            #[cfg(test)]
            icon,
            raster,
        }
    }

    fn rasterize_ribbon_icon(&mut self, icon: &[[u8; 5]]) -> iced::widget::image::Handle {
        assert!(icon.len() <= RIBBON_ICON_CAPACITY);
        self.memory
            .write(
                &mut self.store,
                self.ribbon_icon_input_buffer,
                icon.as_flattened(),
            )
            .expect("send ribbon icon commands to Wasm");
        let raster = self
            .ribbon_icon_raster
            .call(&mut self.store, icon.len() as u32)
            .expect("rasterize ribbon icon in Wasm");
        self.icon_handle(raster)
    }

    fn load() -> Result<Self, wasmi::Error> {
        let engine = Engine::default();
        let module = Module::new(
            &engine,
            include_bytes!(concat!(env!("OUT_DIR"), "/wxele-ui.wasm")),
        )?;
        let mut store = Store::new(&engine, ());
        let instance = Linker::new(&engine).instantiate_and_start(&mut store, &module)?;
        let grid_axis_buffer = instance
            .get_typed_func::<(), u32>(&store, "grid_axis_buffer")?
            .call(&mut store, ())? as usize;
        let preview_page_input_buffer = instance
            .get_typed_func::<(), u32>(&store, "preview_page_input_buffer")?
            .call(&mut store, ())? as usize;
        let metrics = instance
            .get_typed_func::<(), u64>(&store, "ribbon_strip_metrics")?
            .call(&mut store, ())?;
        let ribbon_strip = RibbonStrip {
            single_row_max_height: f32::from((metrics >> 32) as u16),
            spacing: (metrics as u16).into(),
            height: u32::from((metrics >> 16) as u16),
        };
        let data_group_metrics = instance
            .get_typed_func::<(), u32>(&store, "data_group_metrics")?
            .call(&mut store, ())?
            .to_le_bytes()
            .map(u32::from);
        Ok(Self {
            name_control_state: instance.get_typed_func(&store, "name_control_state")?,
            name_control_spec: instance.get_typed_func(&store, "name_control_spec")?,
            visibility: instance.get_typed_func(&store, "ribbon_visibility")?,
            active_tab: instance.get_typed_func(&store, "ribbon_active_tab")?,
            tab_appearance: instance.get_typed_func(&store, "ribbon_tab_appearance")?,
            tab_order: instance.get_typed_func(&store, "ribbon_tab_order")?,
            tab_actions: instance.get_typed_func(&store, "ribbon_tab_actions")?,
            tab_text: instance.get_typed_func(&store, "ribbon_tab_text")?,
            tab_metrics: instance.get_typed_func(&store, "ribbon_tab_metrics")?,
            #[cfg(test)]
            tab_icon: instance.get_typed_func(&store, "ribbon_tab_icon")?,
            tab_viewport: instance.get_typed_func(&store, "ribbon_tab_viewport")?,
            tab_page: instance.get_typed_func(&store, "ribbon_tab_page")?,
            command_page: instance.get_typed_func(&store, "ribbon_command_page")?,
            ribbon_wheel: instance.get_typed_func(&store, "ribbon_wheel_scroll")?,
            tab_reveal: instance.get_typed_func(&store, "ribbon_tab_reveal")?,
            range_reveal: instance.get_typed_func(&store, "ribbon_range_reveal")?,
            ribbon_strip,
            collapsed: instance.get_typed_func(&store, "ribbon_collapsed")?,
            command_layout: instance.get_typed_func(&store, "ribbon_command_layout")?,
            ribbon_regions: instance.get_typed_func(&store, "ribbon_regions")?,
            header: instance.get_typed_func(&store, "ribbon_header")?,
            header_text: instance.get_typed_func(&store, "header_button_text")?,
            header_metrics: instance.get_typed_func(&store, "header_button_metrics")?,
            #[cfg(test)]
            header_icon: instance.get_typed_func(&store, "header_icon")?,
            header_raster: instance.get_typed_func(&store, "header_raster")?,
            tab_raster: instance.get_typed_func(&store, "ribbon_tab_raster")?,
            ribbon_icon_raster: instance.get_typed_func(&store, "ribbon_icon_raster")?,
            toolbar_icon_raster: instance.get_typed_func(&store, "toolbar_icon_raster")?,
            ribbon_icon_input_buffer: instance
                .get_typed_func::<(), u32>(&store, "ribbon_icon_input_buffer")?
                .call(&mut store, ())? as usize,
            memory: instance
                .get_memory(&store, "memory")
                .expect("UI string memory"),
            file: instance.get_typed_func(&store, "ribbon_file")?,
            file_commands: instance.get_typed_func(&store, "ribbon_file_commands")?,
            file_activate: instance.get_typed_func(&store, "ribbon_file_activate")?,
            file_path_submit: instance.get_typed_func(&store, "file_path_submit")?,
            file_text: instance.get_typed_func(&store, "file_button_text")?,
            file_metrics: instance.get_typed_func(&store, "file_button_metrics")?,
            file_icon: instance.get_typed_func(&store, "file_button_icon")?,
            word_decorations: instance.get_typed_func(&store, "ribbon_word_decorations")?,
            word_decoration_text: instance.get_typed_func(&store, "word_decoration_text")?,
            home_number_format: instance.get_typed_func(&store, "home_number_format")?,
            sheet_home_format_state: instance.get_typed_func(&store, "sheet_home_format_state")?,
            sheet_home_format_spec: instance.get_typed_func(&store, "sheet_home_format_spec")?,
            cell_layout_picker_spec: instance.get_typed_func(&store, "cell_layout_picker_spec")?,
            cell_layout_rotation_degrees: instance.get_typed_func(&store, "cell_layout_rotation_degrees")?,
            sheet_dimension_spec: instance.get_typed_func(&store, "sheet_dimension_spec")?,
            sheet_dimension_state: instance.get_typed_func(&store, "sheet_dimension_state")?,
            cell_appearance_order: instance.get_typed_func(&store, "cell_appearance_order")?,
            cell_appearance_label: instance.get_typed_func(&store, "cell_appearance_label")?,
            cell_underline_label: instance.get_typed_func(&store, "cell_underline_label")?,
            cell_color_swatch: instance.get_typed_func(&store, "cell_color_swatch")?,
            home_formats: instance.get_typed_func(&store, "ribbon_home_formats")?,
            home_format_states: instance.get_typed_func(&store, "home_format_states")?,
            ruby_controls: instance.get_typed_func(&store, "ruby_controls")?,
            word_ruby_spec: instance.get_typed_func(&store, "word_ruby_spec")?,
            word_ruby_alignments: instance.get_typed_func(&store, "word_ruby_alignments")?,
            word_paragraph_direction: instance
                .get_typed_func(&store, "word_paragraph_direction")?,
            sheet_ruby_controls: instance.get_typed_func(&store, "sheet_ruby_controls")?,
            ruby_positions_buffer: instance
                .get_typed_func::<(), u32>(&store, "ruby_positions_buffer")?
                .call(&mut store, ())? as usize,
            ruby_neighbor: instance.get_typed_func(&store, "ruby_neighbor")?,
            sheet_ruby_spec: instance.get_typed_func(&store, "sheet_ruby_spec")?,
            chart_trendline_controls: instance
                .get_typed_func(&store, "chart_trendline_controls")?,
            chart_trendline_spec: instance.get_typed_func(&store, "chart_trendline_spec")?,
            chart_display_unit_rows: instance.get_typed_func(&store, "chart_display_unit_rows")?,
            chart_display_unit_spec: instance.get_typed_func(&store, "chart_display_unit_spec")?,
            chart_source_spec: instance.get_typed_func(&store, "chart_source_spec")?,
            chart_source_plan: instance.get_typed_func(&store, "chart_source_plan")?,
            home_font_search_spec: instance.get_typed_func(&store, "home_font_search_spec")?,
            chart_gradient_spec: instance.get_typed_func(&store, "chart_gradient_spec")?,
            chart_bubble_spec: instance.get_typed_func(&store, "chart_bubble_spec")?,
            chart_bubble_states: instance.get_typed_func(&store, "chart_bubble_states")?,
            chart_scatter_spec: instance.get_typed_func(&store, "chart_scatter_spec")?,
            chart_filled_point_spec: instance.get_typed_func(&store, "chart_filled_point_spec")?,
            chart_axis_label_spec: instance.get_typed_func(&store, "chart_axis_label_spec")?,
            word_insert_states: instance.get_typed_func(&store, "word_insert_states")?,
            word_insert_label: instance.get_typed_func(&store, "word_insert_label")?,
            word_table_panel_rows: instance.get_typed_func(&store, "word_table_panel_rows")?,
            word_table_panel_spec: instance.get_typed_func(&store, "word_table_panel_spec")?,
            home_format_text: instance.get_typed_func(&store, "home_format_text")?,
            home_format_metrics: instance.get_typed_func(&store, "home_format_metrics")?,
            home_format_icon: instance.get_typed_func(&store, "home_format_icon")?,
            word_decoration_metrics: instance.get_typed_func(&store, "word_decoration_metrics")?,
            word_decoration_icon: instance.get_typed_func(&store, "word_decoration_icon")?,
            word_decoration_option_label: instance
                .get_typed_func(&store, "word_decoration_option_label")?,
            word_decoration_option_value: instance
                .get_typed_func(&store, "word_decoration_option_value")?,
            print: instance.get_typed_func(&store, "ribbon_print")?,
            print_group: instance.get_typed_func(&store, "print_group")?,
            print_button: instance.get_typed_func(&store, "print_button")?,
            print_button_states: instance.get_typed_func(&store, "print_button_states")?,
            print_field: instance.get_typed_func(&store, "print_field")?,
            print_toggle: instance.get_typed_func(&store, "print_toggle")?,
            chart_print_size_plan: instance.get_typed_func(&store, "chart_print_size_plan")?,
            embedded_chart_print_ribbon: instance
                .get_typed_func(&store, "embedded_chart_print_ribbon")?,
            print_item: instance.get_typed_func(&store, "print_item")?,
            print_target_options: instance.get_typed_func(&store, "print_target_options")?,
            print_target_label: instance.get_typed_func(&store, "print_target_label")?,
            file_print_label: instance.get_typed_func(&store, "file_print_label")?,
            slide_print_target_options: instance
                .get_typed_func(&store, "slide_print_target_options")?,
            slide_print_target_label: instance
                .get_typed_func(&store, "slide_print_target_label")?,
            view_button: instance.get_typed_func(&store, "view_button")?,
            view_commands: instance.get_typed_func(&store, "ribbon_view_commands")?,
            view_groups: instance.get_typed_func(&store, "ribbon_view_groups")?,
            search: instance.get_typed_func(&store, "ribbon_search")?,
            search_button: instance.get_typed_func(&store, "search_button")?,
            clipboard_commands: instance.get_typed_func(&store, "clipboard_commands")?,
            clipboard_button: instance.get_typed_func(&store, "clipboard_button")?,
            slide_structure_commands: instance
                .get_typed_func(&store, "slide_structure_commands")?,
            slide_structure_button: instance.get_typed_func(&store, "slide_structure_button")?,
            sheet_structure_commands: instance
                .get_typed_func(&store, "sheet_structure_commands")?,
            sheet_tab_menu: instance.get_typed_func(&store, "sheet_tab_menu")?,
            sheet_tab_menu_rows: instance.get_typed_func(&store, "sheet_tab_menu_rows")?,
            sheet_tab_menu_axis: instance.get_typed_func(&store, "sheet_tab_menu_axis")?,
            sheet_tab_menu_open: instance.get_typed_func(&store, "sheet_tab_menu_open")?,
            sheet_tab_drag_started: instance.get_typed_func(&store, "sheet_tab_drag_started")?,
            sheet_tab_edge_scroll: instance.get_typed_func(&store, "sheet_tab_edge_scroll")?,
            sheet_tab_drop_target: instance.get_typed_func(&store, "sheet_tab_drop_target")?,
            sheet_structure_button: instance.get_typed_func(&store, "sheet_structure_button")?,
            sheet_tab_style: instance.get_typed_func(&store, "sheet_tab_style")?,
            slide_option_prefix: instance.get_typed_func(&store, "slide_option_prefix")?,
            slide_picker: instance.get_typed_func(&store, "slide_picker")?,
            slide_picker_select: instance.get_typed_func(&store, "slide_picker_select")?,
            slide_handout_commands: instance.get_typed_func(&store, "slide_handout_commands")?,
            slide_handout_button: instance.get_typed_func(&store, "slide_handout_button")?,
            slide_handout_options: instance.get_typed_func(&store, "slide_handout_options")?,
            pivot_value_option: instance.get_typed_func(&store, "pivot_value_option")?,
            slide_handout_option_label: instance
                .get_typed_func(&store, "slide_handout_option_label")?,
            data_controls: instance.get_typed_func(&store, "data_controls")?,
            data_group_plan: instance.get_typed_func(&store, "data_group_plan")?,
            data_group_label: instance.get_typed_func(&store, "data_group_label")?,
            data_group_metrics,
            data_button: instance.get_typed_func(&store, "data_button")?,
            pivot_print_button_state: instance
                .get_typed_func(&store, "pivot_print_button_state")?,
            dimension_groups: instance.get_typed_func(&store, "dimension_groups")?,
            dimension_enabled: instance.get_typed_func(&store, "dimension_enabled")?,
            dimension_button: instance.get_typed_func(&store, "dimension_button")?,
            sections: instance.get_typed_func(&store, "ribbon_sections")?,
            workspace: instance.get_typed_func(&store, "workspace_layout")?,
            workspace_accessories: instance.get_typed_func(&store, "workspace_accessories")?,
            workspace_regions: instance.get_typed_func(&store, "workspace_regions")?,
            close_confirmation: instance.get_typed_func(&store, "close_confirmation")?,
            close_confirmation_layout: instance
                .get_typed_func(&store, "close_confirmation_layout")?,
            print_warning_panel: instance.get_typed_func(&store, "print_warning_panel")?,
            slide_workspace_layout: instance.get_typed_func(&store, "slide_workspace_layout")?,
            slide_edit_preview: instance.get_typed_func(&store, "slide_edit_preview")?,
            slide_notes_portions: instance.get_typed_func(&store, "slide_notes_portions")?,
            slide_notes_image_size: instance.get_typed_func(&store, "slide_notes_image_size")?,
            slide_workspace_label: instance.get_typed_func(&store, "slide_workspace_label")?,
            grid_axis: instance.get_typed_func(&store, "grid_axis")?,
            grid_axis_buffer,
            grid_drag_heading: instance.get_typed_func(&store, "grid_drag_heading")?,
            grid_heading_region: instance.get_typed_func(&store, "grid_heading_region")?,
            grid_resize_boundary: instance.get_typed_func(&store, "grid_resize_boundary")?,
            grid_heading_drag_actions: instance
                .get_typed_func(&store, "grid_heading_drag_actions")?,
            grid_break_axis_buffer: instance
                .get_typed_func::<(), u32>(&store, "grid_break_axis_buffer")?
                .call(&mut store, ())? as usize,
            grid_break_boundary: instance.get_typed_func(&store, "grid_break_boundary")?,
            grid_outline_button: instance.get_typed_func(&store, "grid_outline_button")?,
            grid_drawing_hit: instance.get_typed_func(&store, "grid_drawing_hit")?,
            grid_drawing_rect: instance.get_typed_func(&store, "grid_drawing_rect")?,
            grid_inline_editor: instance.get_typed_func(&store, "grid_inline_editor")?,
            grid_inline_font: instance.get_typed_func(&store, "grid_inline_font")?,
            grid_inline_colors: instance.get_typed_func(&store, "grid_inline_colors")?,
            grid_inline_alignment: instance.get_typed_func(&store, "grid_inline_alignment")?,
            grid_pointer: instance.get_typed_func(&store, "grid_pointer")?,
            grid_cell_release: instance.get_typed_func(&store, "grid_cell_release")?,
            grid_heading_geometry: instance.get_typed_func(&store, "grid_heading_geometry")?,
            grid_cell_drag_update: instance.get_typed_func(&store, "grid_cell_drag_update")?,
            grid_cell_click_matches: instance.get_typed_func(&store, "grid_cell_click_matches")?,
            grid_commit_navigation: instance.get_typed_func(&store, "grid_commit_navigation")?,
            grid_neighbor_span: instance.get_typed_func(&store, "grid_neighbor_span")?,
            grid_reveal_axis: instance.get_typed_func(&store, "grid_reveal_axis")?,
            grid_fill_range: instance.get_typed_func(&store, "grid_fill_range")?,
            grid_fill_handle: instance.get_typed_func(&store, "grid_fill_handle")?,
            formula_ruby_preview: instance.get_typed_func(&store, "formula_ruby_preview")?,
            formula_bar_label: instance.get_typed_func(&store, "formula_bar_label")?,
            grid_fill_handle_hit: instance.get_typed_func(&store, "grid_fill_handle_hit")?,
            grid_dimension_resize: instance.get_typed_func(&store, "grid_dimension_resize")?,
            grid_handle_release: instance.get_typed_func(&store, "grid_handle_release")?,
            grid_context_commands: instance.get_typed_func(&store, "grid_context_commands")?,
            grid_context_label: instance.get_typed_func(&store, "grid_context_label")?,
            grid_context_vertical_bounds: instance
                .get_typed_func(&store, "grid_context_vertical_bounds")?,
            grid_context_horizontal_bounds: instance
                .get_typed_func(&store, "grid_context_horizontal_bounds")?,
            grid_context_style: instance.get_typed_func(&store, "grid_context_style")?,
            sheet_fill_picker: instance.get_typed_func(&store, "sheet_fill_picker")?,
            grid_context_open_allowed: instance
                .get_typed_func(&store, "grid_context_open_allowed")?,
            grid_context_selection_actions: instance
                .get_typed_func(&store, "grid_context_selection_actions")?,
            grid_context_key_item: instance.get_typed_func(&store, "grid_context_key_item")?,
            grid_context_reveal_offset: instance
                .get_typed_func(&store, "grid_context_reveal_offset")?,
            grid_wheel_columns: instance.get_typed_func(&store, "grid_wheel_columns")?,
            grid_wheel_axes: instance.get_typed_func(&store, "grid_wheel_axes")?,
            grid_break_drag_scroll: instance.get_typed_func(&store, "grid_break_drag_scroll")?,
            grid_break_drag_target_allowed: instance
                .get_typed_func(&store, "grid_break_drag_target_allowed")?,
            grid_break_drop: instance.get_typed_func(&store, "grid_break_drop")?,
            grid_page_label_center: instance.get_typed_func(&store, "grid_page_label_center")?,
            grid_page_label_hit: instance.get_typed_func(&store, "grid_page_label_hit")?,
            grid_break_hits: instance.get_typed_func(&store, "grid_break_hits")?,
            grid_break_hits_buffer: instance
                .get_typed_func::<(), u32>(&store, "grid_break_hits_buffer")?
                .call(&mut store, ())? as usize,
            grid_held_selection_step: instance.get_typed_func(&store, "grid_held_selection_step")?,
            grid_drag_edge: instance.get_typed_func(&store, "grid_drag_edge")?,
            grid_frozen_drag_step: instance.get_typed_func(&store, "grid_frozen_drag_step")?,
            grid_edge_scroll_progress: instance.get_typed_func(&store, "grid_edge_scroll_progress")?,
            grid_clamp_drag_point: instance.get_typed_func(&store, "grid_clamp_drag_point")?,
            grid_address_width: instance.get_typed_func(&store, "grid_address_width")?,
            sheet_scroll_thumb: instance.get_typed_func(&store, "sheet_scroll_thumb")?,
            sheet_scroll_track: instance.get_typed_func(&store, "sheet_scroll_track")?,
            sheet_scroll_seek: instance.get_typed_func(&store, "sheet_scroll_seek")?,
            shortcut: instance.get_typed_func(&store, "keyboard_shortcut")?,
            word_outline_label: instance.get_typed_func(&store, "word_outline_label")?,
            word_shortcut: instance.get_typed_func(&store, "word_shortcut")?,
            show_target: instance.get_typed_func(&store, "show_target")?,
            preview_page: instance.get_typed_func(&store, "preview_page")?,
            preview_page_from_text: instance.get_typed_func(&store, "preview_page_from_text")?,
            preview_wheel: instance.get_typed_func(&store, "preview_wheel")?,
            preview_page_input_buffer,
            preview_layout: instance.get_typed_func(&store, "preview_layout")?,
            chart_sheet_layout: instance.get_typed_func(&store, "chart_sheet_layout")?,
            preview_toolbar: instance.get_typed_func(&store, "preview_toolbar")?,
            preview_compact_widths: instance.get_typed_func(&store, "preview_compact_widths")?,
            preview_output_state: instance.get_typed_func(&store, "preview_output_state")?,
            preview_label: instance.get_typed_func(&store, "preview_label")?,
            preview_zoom_options: instance.get_typed_func(&store, "preview_zoom_options")?,
            preview_zoom_step: instance.get_typed_func(&store, "preview_zoom_step")?,
            ui_scale_step: instance.get_typed_func(&store, "ui_scale_step")?,
            store,
        })
    }

    fn bytes(&self, descriptor: u64) -> &[u8] {
        let offset = descriptor as u32 as usize;
        let length = (descriptor >> 32) as usize;
        self.memory
            .data(&self.store)
            .get(offset..)
            .and_then(|slice| slice.get(..length))
            .expect("UI data is in Wasm memory")
    }

    fn text(&self, descriptor: u64) -> String {
        std::str::from_utf8(self.bytes(descriptor))
            .expect("UI label is UTF-8")
            .to_owned()
    }

    fn icon_handle(&self, descriptor: u64) -> iced::widget::image::Handle {
        let raster = self.bytes(descriptor);
        let side = crate::ui_abi::HEADER_RASTER_SIDE;
        assert_eq!(raster.len(), side * side * 4);
        iced::widget::image::Handle::from_rgba(side as u32, side as u32, raster.to_vec())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct RibbonCommandLayout {
    pub(super) height: u32,
    pub(super) fixed_height: bool,
    pub(super) can_expand: bool,
    pub(super) home: bool,
    pub(super) horizontal_wheel: bool,
    pub(super) children: [u8; 3],
    pub(super) horizontal: [u32; 2],
    pub(super) vertical: [u32; 2],
    pub(super) padding: [u8; 2],
}

#[cfg(test)]
fn ribbon_command_layout(name: &str, kind: Kind, expanded: bool) -> RibbonCommandLayout {
    ribbon_layout_for_mode(name, kind, expanded, false)
}

pub(super) fn ribbon_layout_for_mode(
    name: &str,
    kind: Kind,
    expanded: bool,
    single_row: bool,
) -> RibbonCommandLayout {
    let mode = i32::from(expanded) * crate::ui_abi::RIBBON_DRAW_EXPANDED
        | i32::from(single_row) * crate::ui_abi::RIBBON_DRAW_SINGLE;
    let index = ribbon_tab_index(name).map_or(-1, |index| index as i32);
    let layout = UI.with_borrow_mut(|ui| {
        ui.command_layout
            .call(
                &mut ui.store,
                (index, document_kind_code(kind), mode),
            )
            .expect("read ribbon command layout in Wasm")
    });
    let [
        height,
        flags,
        horizontal,
        horizontal_thumb,
        vertical,
        vertical_thumb,
        right,
        bottom_and_height_policy,
    ] = layout.to_le_bytes();
    RibbonCommandLayout {
        height: height.into(),
        can_expand: bottom_and_height_policy & crate::ui_abi::RIBBON_COMMAND_DETAILS != 0,
        fixed_height: bottom_and_height_policy & crate::ui_abi::RIBBON_COMMAND_FIXED_HEIGHT != 0,
        home: flags & crate::ui_abi::RIBBON_COMMAND_HOME != 0,
        horizontal_wheel: flags & crate::ui_abi::RIBBON_COMMAND_WHEEL != 0,
        children: [flags & 3, (flags >> 2) & 3, (flags >> 4) & 3],
        horizontal: [horizontal.into(), horizontal_thumb.into()],
        vertical: [vertical.into(), vertical_thumb.into()],
        padding: [
            right,
            bottom_and_height_policy
                & !(crate::ui_abi::RIBBON_COMMAND_FIXED_HEIGHT | crate::ui_abi::RIBBON_COMMAND_DETAILS),
        ],
    }
}

pub(super) fn toolbar_icon(icon: ToolbarIcon) -> &'static iced::widget::image::Handle {
    static ICONS: [OnceLock<iced::widget::image::Handle>; ToolbarIcon::ALL.len()] =
        [const { OnceLock::new() }; ToolbarIcon::ALL.len()];
    ICONS[icon as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let descriptor = ui
                .toolbar_icon_raster
                .call(&mut ui.store, icon as u32)
                .expect("rasterize toolbar icon in Wasm");
            ui.icon_handle(descriptor)
        })
    })
}

pub(super) fn preview_page(index: usize, count: usize, delta: i32) -> usize {
    UI.with_borrow_mut(|ui| {
        ui.preview_page
            .call(&mut ui.store, (index as u64, count as u64, delta))
            .expect("change preview page in Wasm") as usize
    })
}

pub(super) fn preview_page_from_text(text: &str, count: usize) -> Option<usize> {
    if text.len() > crate::ui_abi::PREVIEW_PAGE_INPUT_CAPACITY {
        return None;
    }
    UI.with_borrow_mut(|ui| {
        ui.memory
            .write(&mut ui.store, ui.preview_page_input_buffer, text.as_bytes())
            .expect("write preview page input in Wasm");
        let page = ui
            .preview_page_from_text
            .call(&mut ui.store, (text.len() as u32, count as u64))
            .expect("read preview page input in Wasm");
        (page != 0).then_some(page as usize)
    })
}

pub(super) struct PreviewToolbar {
    pub page_width: u32,
    pub text_size: u32,
    pub counter_size: u32,
    pub spacing: u32,
    pub zoom_width: u32,
    pub show_locations: bool,
    pub location_limit: u32,
}

pub(super) struct PreviewCompactWidths {
    pub navigation: u32,
    pub page_number: u32,
    pub zoom: u32,
    pub locale: u32,
    pub output_pages: u32,
    pub sheet_scope: u32,
}

pub(super) fn preview_compact_widths() -> PreviewCompactWidths {
    UI.with_borrow_mut(|ui| {
        let [navigation, page_number, zoom, locale, output_pages, sheet_scope, _, _] = ui
            .preview_compact_widths
            .call(&mut ui.store, ())
            .expect("read compact preview widths in Wasm")
            .to_le_bytes();
        PreviewCompactWidths {
            navigation: navigation.into(),
            page_number: page_number.into(),
            zoom: zoom.into(),
            locale: locale.into(),
            output_pages: output_pages.into(),
            sheet_scope: sheet_scope.into(),
        }
    })
}

pub(super) fn preview_toolbar(kind: Kind, locations: usize) -> PreviewToolbar {
    UI.with_borrow_mut(|ui| {
        let [width, text, counter, spacing, zoom, visible, low, high] = ui
            .preview_toolbar
            .call(
                &mut ui.store,
                (
                    document_kind_code(kind),
                    u32::try_from(locations).unwrap_or(u32::MAX),
                ),
            )
            .expect("read preview toolbar in Wasm")
            .to_le_bytes();
        PreviewToolbar {
            page_width: width.into(),
            text_size: text.into(),
            counter_size: counter.into(),
            spacing: spacing.into(),
            zoom_width: zoom.into(),
            show_locations: visible != 0,
            location_limit: u16::from_le_bytes([low, high]).into(),
        }
    })
}

pub(super) fn preview_output_state(pages: usize, has_range: bool) -> [bool; 3] {
    use crate::ui_abi::{PREVIEW_CAN_CLEAR_PAGE_RANGE, PREVIEW_CAN_OUTPUT, PREVIEW_SHOW_PAGE_RANGE};
    let state = UI.with_borrow_mut(|ui| {
        ui.preview_output_state
            .call(
                &mut ui.store,
                (pages.try_into().unwrap_or(u32::MAX), u32::from(has_range)),
            )
            .expect("read preview output state in Wasm")
    });
    [
        PREVIEW_CAN_OUTPUT,
        PREVIEW_SHOW_PAGE_RANGE,
        PREVIEW_CAN_CLEAR_PAGE_RANGE,
    ]
    .map(|flag| state & flag != 0)
}

pub(super) fn preview_label(kind: Kind, label: PreviewLabel) -> &'static str {
    static LABELS: OnceLock<[[String; PreviewLabel::COUNT]; 3]> = OnceLock::new();
    &LABELS.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            std::array::from_fn(|kind| {
                std::array::from_fn(|label| {
                    let descriptor = ui
                        .preview_label
                        .call(&mut ui.store, (kind as i32, label as u32))
                        .expect("read preview label in Wasm");
                    ui.text(descriptor)
                })
            })
        })
    })[document_kind_code(kind) as usize][label as usize]
}

pub(super) fn preview_zoom_options() -> Vec<u32> {
    UI.with_borrow_mut(|ui| {
        let descriptor = ui
            .preview_zoom_options
            .call(&mut ui.store, ())
            .expect("read preview zoom options in Wasm");
        let (numbers, remainder) = ui.bytes(descriptor).as_chunks::<4>();
        assert!(remainder.is_empty());
        numbers.iter().copied().map(u32::from_le_bytes).collect()
    })
}

#[cfg(test)]
fn preview_size(page: [f32; 2], viewport: [f32; 2], zoom: u32) -> [f32; 2] {
    preview_layout(page, viewport, zoom).page
}

pub(super) struct ChartSheetLayout {
    pub rect: iced::Rectangle,
    pub density: f32,
    pub hit: bool,
}

pub(super) fn chart_sheet_layout(
    chart: [f32; 2],
    viewport: iced::Size,
    pointer: Option<iced::Point>,
) -> Option<ChartSheetLayout> {
    UI.with_borrow_mut(|ui| {
        let [x, y] = pointer.map_or([f32::NAN; 2], |point| [point.x, point.y]);
        let descriptor = ui
            .chart_sheet_layout
            .call(
                &mut ui.store,
                (chart[0], chart[1], viewport.width, viewport.height, x, y),
            )
            .expect("lay out chart sheet in Wasm");
        if descriptor == 0 {
            return None;
        }
        let (words, remainder) = ui.bytes(descriptor).as_chunks::<4>();
        assert!(remainder.is_empty());
        let [x, y, width, height, density, hit] = words else {
            panic!("invalid chart sheet layout from Wasm");
        };
        let float = |word: &[u8; 4]| f32::from_le_bytes(*word);
        Some(ChartSheetLayout {
            rect: iced::Rectangle {
                x: float(x),
                y: float(y),
                width: float(width),
                height: float(height),
            },
            density: float(density),
            hit: u32::from_le_bytes(*hit) != 0,
        })
    })
}

pub(super) struct PreviewLayout {
    pub page: [f32; 2],
    pub content: [f32; 2],
    pub scroll: PreviewScroll,
    pub background: [u8; 4],
    pub raster_scale: f32,
}

pub(super) fn preview_layout(page: [f32; 2], viewport: [f32; 2], zoom: u32) -> PreviewLayout {
    UI.with_borrow_mut(|ui| {
        let descriptor = ui
            .preview_layout
            .call(
                &mut ui.store,
                (page[0], page[1], viewport[0], viewport[1], zoom),
            )
            .expect("lay out preview page in Wasm");
        let (words, remainder) = ui.bytes(descriptor).as_chunks::<4>();
        assert!(remainder.is_empty());
        let [
            width,
            height,
            content_width,
            content_height,
            scroll,
            background,
            raster_scale,
        ] = words
        else {
            panic!("invalid preview layout from Wasm");
        };
        let pixels = |value: &[u8; 4]| f32::from_bits(u32::from_le_bytes(*value));
        PreviewLayout {
            page: [pixels(width), pixels(height)],
            content: [pixels(content_width), pixels(content_height)],
            scroll: PreviewScroll::from_code(u32::from_le_bytes(*scroll))
                .expect("valid preview scroll mode"),
            background: *background,
            raster_scale: pixels(raster_scale),
        }
    })
}

pub(super) fn word_outline_labels() -> [&'static str; 10] {
    static LABELS: [OnceLock<String>; 10] = [const { OnceLock::new() }; 10];
    std::array::from_fn(|index| {
        LABELS[index].get_or_init(|| {
            UI.with_borrow_mut(|ui| {
                let label = ui.word_outline_label.call(&mut ui.store, index as u32)
                    .expect("read paragraph outline level from Wasm");
                ui.text(label)
            })
        }).as_str()
    })
}

pub(super) fn word_list_labels() -> [&'static str; 8] {
    static LABELS: [OnceLock<String>; 8] = [const { OnceLock::new() }; 8];
    std::array::from_fn(|index| {
        LABELS[index].get_or_init(|| {
            UI.with_borrow_mut(|ui| {
                let label = ui.word_outline_label.call(&mut ui.store, 10 + index as u32)
                    .expect("read list command from Wasm");
                ui.text(label)
            })
        }).as_str()
    })
}

pub(super) fn word_shortcut(key: char) -> crate::ui_abi::WordShortcut {
    use crate::ui_abi::WordShortcut::*;
    let index = UI.with_borrow_mut(|ui| {
        ui.word_shortcut.call(&mut ui.store, key.into())
            .expect("resolve document shortcut in Wasm")
    });
    [Default, Bold, Italic, Underline, Left, Center, Right, Justify, PageBreak, SingleSpace, OneAndHalfSpace, DoubleSpace, SoftBreak][index as usize]
}

pub(super) fn keyboard_shortcut(key: u32, control: bool, command: bool, shift: bool) -> Shortcut {
    let modifiers = (u32::from(control) * MOD_CONTROL)
        | (u32::from(command) * MOD_COMMAND)
        | (u32::from(shift) * MOD_SHIFT);
    let action = UI.with_borrow_mut(|ui| {
        ui.shortcut
            .call(&mut ui.store, (key, modifiers))
            .expect("resolve keyboard shortcut in Wasm")
    });
    use Shortcut::*;
    [
        None,
        ToggleRibbon,
        Save,
        SaveAs,
        Open,
        Undo,
        Redo,
        Preview,
        Find,
        ToggleFormulas,
        ClearCellContents,
        CancelCellDraft,
        CutCells,
        CopyCells,
        PasteCells,
        EditCell,
        CommitCellAcross,
        MoveCellSelection,
        FormatCells,
        PreviewPreviousPage,
        PreviewNextPage,
        PreviewFirstPage,
        PreviewLastPage,
        MoveSheet,
        CycleFormulaReference,
        FillDown,
        FillRight,
        SelectRegion,
        RefreshPivot,
        RefreshAllPivots,
        CellBold,
        CellItalic,
        CellUnderline,
        PasteValues,
        RepeatSearch,
        InsertToday,
        InsertCurrentTime,
        HideRows,
        ShowRows,
        HideColumns,
        ShowColumns,
        FormatGrouped,
        FormatTime,
        FormatDate,
        FormatYen,
        FormatPercent,
        FormatScientific,
        NextCorner,
        RevealCell,
        CollapseRange,
        NewDocumentTab,
        CloseDocumentTab,
        CycleDocumentTab,
        SelectSheetRows,
        SelectSheetColumns,
        InsertSheetDimension,
        DeleteSheetDimension,
        FirstPrecedent,
        FirstDependent,
        PreviousReference,
        NextReference,
        OutlineCells,
        ClearCellBorders,
    ][action as usize]
}

pub(super) fn grid_outline_button(
    row: bool,
    start: f32,
    extent: f32,
    header_end: f32,
    depth: u8,
    adjacent_depth: u8,
    pointer: Option<iced::Point>,
) -> Option<iced::Rectangle> {
    let pointer = pointer.unwrap_or(iced::Point::new(f32::NAN, f32::NAN));
    let packed = UI.with_borrow_mut(|ui| {
        ui.grid_outline_button
            .call(
                &mut ui.store,
                (
                    row.into(),
                    start,
                    extent,
                    header_end,
                    depth.into(),
                    adjacent_depth.into(),
                    pointer.x,
                    pointer.y,
                ),
            )
            .expect("position grid outline button in Wasm")
    });
    let size = crate::ui_abi::GRID_OUTLINE_BUTTON_SIZE;
    let axis_size = extent.min(size);
    (packed != u64::MAX).then(|| {
        iced::Rectangle::new(
            iced::Point::new(
                f32::from_bits(packed as u32),
                f32::from_bits((packed >> 32) as u32),
            ),
            if row {
                iced::Size::new(size, axis_size)
            } else {
                iced::Size::new(axis_size, size)
            },
        )
    })
}

pub(super) fn grid_drawing_rect(
    [x, y, width, height]: [f32; 4],
    [scroll_x, scroll_y]: [f32; 2],
    [heading_width, heading_height]: [f32; 2],
    viewport: f32,
    rtl: bool,
) -> iced::Rectangle {
    UI.with_borrow_mut(|ui| {
        let descriptor = ui
            .grid_drawing_rect
            .call(
                &mut ui.store,
                (
                    x,
                    y,
                    width,
                    height,
                    scroll_x,
                    scroll_y,
                    heading_width,
                    heading_height,
                    viewport,
                    rtl.into(),
                ),
            )
            .expect("project drawing placement in Wasm");
        grid_rectangle(ui, descriptor)
    })
}

fn grid_rectangle(ui: &UiRuntime, descriptor: u64) -> iced::Rectangle {
    let (words, remainder) = ui.bytes(descriptor).as_chunks::<4>();
    assert!(remainder.is_empty());
    let &[x, y, width, height] = words else {
        panic!("invalid grid rectangle from Wasm");
    };
    iced::Rectangle {
        x: f32::from_le_bytes(x),
        y: f32::from_le_bytes(y),
        width: f32::from_le_bytes(width),
        height: f32::from_le_bytes(height),
    }
}

pub(super) fn grid_inline_colors(
    base: [u8; 3],
    display: Option<[u8; 3]>,
    solid_fill: Option<[u8; 3]>,
) -> (iced::Color, iced::Color) {
    let encode = |[r, g, b]: [u8; 3], present| u32::from_le_bytes([r, g, b, present]);
    let optional = |rgb: Option<[u8; 3]>| rgb.map_or(0, |color| encode(color, 1));
    let colors = UI.with_borrow_mut(|ui| {
        ui.grid_inline_colors
            .call(
                &mut ui.store,
                (encode(base, 0), optional(display), optional(solid_fill)),
            )
            .expect("choose cell editor colors in Wasm")
    });
    let [r, g, b, _, paper_r, paper_g, paper_b, _] = colors.to_le_bytes();
    (
        iced::Color::from_rgb8(r, g, b),
        iced::Color::from_rgb8(paper_r, paper_g, paper_b),
    )
}

#[test]
fn grid_inline_colors_preserves_black_and_uses_white_without_a_solid_fill() {
    use iced::Color;
    let base = [10, 20, 30];
    assert_eq!(
        grid_inline_colors(base, None, None),
        (Color::from_rgb8(10, 20, 30), Color::WHITE)
    );
    assert_eq!(
        grid_inline_colors(base, Some([0; 3]), Some([0; 3])),
        (Color::BLACK, Color::BLACK)
    );
}

pub(super) fn grid_inline_alignment(
    horizontal: &str,
    vertical: &str,
    rtl: bool,
) -> (iced::alignment::Horizontal, iced::alignment::Vertical) {
    use iced::alignment::{Horizontal, Vertical};
    let horizontal = match horizontal {
        "center" | "centerContinuous" => 1,
        "right" => 2,
        "general" => 3,
        _ => 0,
    };
    let vertical = match vertical {
        "top" => 1,
        "bottom" => 2,
        _ => 0,
    };
    let [horizontal, vertical, _, _] = UI.with_borrow_mut(|ui| {
        ui.grid_inline_alignment
            .call(&mut ui.store, (horizontal, vertical, rtl.into()))
            .expect("align grid inline editor in Wasm")
            .to_le_bytes()
    });
    (
        match horizontal {
            1 => Horizontal::Center,
            2 => Horizontal::Right,
            _ => Horizontal::Left,
        },
        match vertical {
            1 => Vertical::Top,
            2 => Vertical::Bottom,
            _ => Vertical::Center,
        },
    )
}

pub(super) fn grid_inline_font(points: f32, row_height: f32) -> (f32, f32) {
    let metrics = UI.with_borrow_mut(|ui| {
        ui.grid_inline_font
            .call(&mut ui.store, (points, row_height))
            .expect("size grid inline editor text in Wasm")
    });
    (
        f32::from_bits(metrics as u32),
        f32::from_bits((metrics >> 32) as u32),
    )
}

#[test]
fn grid_inline_alignment_resolves_general_by_sheet_direction() {
    use iced::alignment::{Horizontal, Vertical};
    assert_eq!(
        grid_inline_alignment("general", "bottom", true),
        (Horizontal::Right, Vertical::Bottom)
    );
    assert_eq!(
        grid_inline_alignment("general", "top", false),
        (Horizontal::Left, Vertical::Top)
    );
    assert_eq!(
        grid_inline_alignment("centerContinuous", "center", true),
        (Horizontal::Center, Vertical::Center)
    );
}

#[test]
fn grid_inline_font_fits_the_row_and_keeps_a_minimum_size() {
    assert_eq!(grid_inline_font(12., 30.).0, 16.);
    assert_eq!(grid_inline_font(18., 18.).1, 12.);
    assert_eq!(grid_inline_font(18., 5.).0, 1.);
}

pub(super) fn grid_inline_editor(
    [left, top, right, viewport_bottom]: [f32; 4],
    cell: Option<[f32; 4]>,
    minimum_height: f32,
    preferred_width: f32,
    alignment: iced::alignment::Horizontal,
) -> iced::Rectangle {
    use iced::alignment::Horizontal;
    let [start, y, end, bottom] = cell.unwrap_or_default();
    let alignment = if cell.is_none() {
        -1
    } else {
        match alignment {
            Horizontal::Left => 0,
            Horizontal::Center => 1,
            Horizontal::Right => 2,
        }
    };
    UI.with_borrow_mut(|ui| {
        let descriptor = ui
            .grid_inline_editor
            .call(
                &mut ui.store,
                (
                    left,
                    top,
                    right,
                    viewport_bottom,
                    start,
                    y,
                    end,
                    bottom,
                    minimum_height,
                    preferred_width,
                    alignment,
                ),
            )
            .expect("position grid inline editor in Wasm");
        grid_rectangle(ui, descriptor)
    })
}

pub(super) fn grid_drawing_hit(point: iced::Point, corners: [[f32; 2]; 4]) -> bool {
    let [[ax, ay], [bx, by], [cx, cy], [dx, dy]] = corners;
    UI.with_borrow_mut(|ui| {
        ui.grid_drawing_hit
            .call(
                &mut ui.store,
                (point.x, point.y, ax, ay, bx, by, cx, cy, dx, dy),
            )
            .expect("hit-test drawing outline in Wasm")
            != 0
    })
}

pub(super) fn grid_handle_release(has_target: bool, over_handle: bool, double_click: bool) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.grid_handle_release
            .call(
                &mut ui.store,
                (has_target.into(), over_handle.into(), double_click.into()),
            )
            .expect("resolve grid handle release in Wasm")
    })
}

pub(super) fn grid_dimension_resize(
    coordinate: f32,
    start: f32,
    edge: f32,
    original: f32,
    pixels_per_point: f32,
    column: bool,
) -> Option<(f32, f32)> {
    let layout = UI.with_borrow_mut(|ui| {
        ui.grid_dimension_resize
            .call(
                &mut ui.store,
                (
                    coordinate,
                    start,
                    edge,
                    original,
                    pixels_per_point,
                    column.into(),
                ),
            )
            .expect("resize sheet dimension in Wasm")
    });
    (layout != u64::MAX).then(|| {
        (
            f32::from_bits(layout as u32),
            f32::from_bits((layout >> 32) as u32),
        )
    })
}

pub(super) fn formula_ruby_preview(
    has_reading: bool,
    visible: bool,
    editable: bool,
    inline: bool,
) -> [u8; 8] {
    UI.with_borrow_mut(|ui| {
        ui.formula_ruby_preview
            .call(
                &mut ui.store,
                (
                    has_reading.into(),
                    visible.into(),
                    editable.into(),
                    inline.into(),
                ),
            )
            .expect("choose formula bar ruby controls in Wasm")
            .to_le_bytes()
    })
}

pub(super) fn formula_bar_label(mode: u8, detail: bool) -> String {
    UI.with_borrow_mut(|ui| {
        let label = ui
            .formula_bar_label
            .call(&mut ui.store, (mode.into(), detail.into()))
            .expect("read formula bar label in Wasm");
        ui.text(label)
    })
}

#[test]
fn formula_ruby_preview_keeps_readings_visible_during_editing() {
    use crate::ui_abi::{FORMULA_RUBY_ADD, FORMULA_RUBY_HIDDEN, FORMULA_RUBY_VISIBLE};
    assert_eq!(
        formula_ruby_preview(false, false, true, false),
        [FORMULA_RUBY_ADD, 0, 9, 30, 13, 4, 7, 6]
    );
    assert_eq!(formula_ruby_preview(false, false, true, true)[0], 0);
    assert_eq!(formula_ruby_preview(false, false, false, false)[0], 0);
    assert_eq!(
        &formula_ruby_preview(true, false, true, false)[..2],
        &[FORMULA_RUBY_HIDDEN, 1]
    );
    assert_eq!(
        &formula_ruby_preview(true, true, true, true)[..2],
        &[FORMULA_RUBY_VISIBLE, 0]
    );
    assert_eq!(
        &formula_ruby_preview(true, true, false, false)[..2],
        &[FORMULA_RUBY_VISIBLE, 0]
    );
    assert_eq!(formula_bar_label(FORMULA_RUBY_HIDDEN, true), "表示");
    assert_eq!(formula_bar_label(FORMULA_RUBY_VISIBLE, true), "隠す");
    assert_eq!(formula_bar_label(crate::ui_abi::FORMULA_RUBY_UPDATE, false), "ルビ更新");
    assert_eq!(formula_bar_label(crate::ui_abi::FORMULA_AGGREGATE + 1, false), "平均");
}

pub(super) fn grid_fill_handle(
    [x, y]: [f32; 2],
    [left, right, height]: [f32; 3],
) -> Option<iced::Rectangle> {
    let layout = UI.with_borrow_mut(|ui| {
        ui.grid_fill_handle
            .call(&mut ui.store, (x, y, left, right, height))
            .expect("position fill handle in Wasm")
    });
    let size = crate::ui_abi::GRID_FILL_HANDLE_SIZE;
    (layout != u64::MAX).then(|| {
        iced::Rectangle::new(
            iced::Point::new(
                f32::from_bits(layout as u32),
                f32::from_bits((layout >> 32) as u32),
            ),
            iced::Size::new(size, size),
        )
    })
}

pub(super) fn grid_fill_handle_hit(
    point: iced::Point,
    handle: iced::Rectangle,
    [left, top, right]: [f32; 3],
    rtl: bool,
) -> bool {
    UI.with_borrow_mut(|ui| {
        ui.grid_fill_handle_hit
            .call(
                &mut ui.store,
                (
                    point.x,
                    point.y,
                    handle.x,
                    handle.y,
                    left,
                    top,
                    right,
                    rtl.into(),
                ),
            )
            .expect("hit-test fill handle in Wasm")
            != 0
    })
}

pub(super) fn grid_fill_range(
    (row, column): (u32, u32),
    (top, left, bottom, right): (u32, u32, u32, u32),
) -> Option<(crate::sheet_edit::Axis, u32, u32)> {
    use crate::sheet_edit::Axis;
    let range = UI.with_borrow_mut(|ui| {
        ui.grid_fill_range
            .call(&mut ui.store, (row, column, top, left, bottom, right))
            .expect("choose the spreadsheet fill direction in Wasm")
    });
    let axis = if range >> 63 == 0 {
        Axis::Row
    } else {
        Axis::Column
    };
    (range != 0).then_some((axis, range as u32, ((range >> 32) as u32) & 0x7fff_ffff))
}

#[test]
fn fill_range_uses_the_dominant_axis_and_excludes_the_source() {
    use crate::sheet_edit::Axis::{Column, Row};
    let source = (4, 4, 6, 6);
    assert_eq!(grid_fill_range((5, 5), source), None);
    assert_eq!(grid_fill_range((8, 8), source), Some((Row, 7, 8)));
    assert_eq!(grid_fill_range((2, 3), source), Some((Row, 2, 3)));
    assert_eq!(grid_fill_range((7, 9), source), Some((Column, 7, 9)));
    assert_eq!(grid_fill_range((7, 1), source), Some((Column, 1, 3)));
}

pub(super) fn grid_context_commands(
    editable: bool,
    text_cell: bool,
    heading: Option<(crate::sheet_edit::Axis, u32)>,
    phonetics_visible: Option<bool>,
    pivot_value: bool,
) -> impl Iterator<Item = (crate::ui_abi::GridContextCommand, bool)> {
    use crate::ui_abi::GridContextCommand as C;
    let heading = heading.map_or(0, |(axis, commands)| {
        use crate::sheet_edit::Axis;
        use crate::ui_abi::{
            GRID_CONTEXT_COLUMN_HEADING, GRID_CONTEXT_HEADING_MASK_SHIFT, GRID_CONTEXT_ROW_HEADING,
        };
        let kind = match axis {
            Axis::Row => GRID_CONTEXT_ROW_HEADING,
            Axis::Column => GRID_CONTEXT_COLUMN_HEADING,
        };
        kind | ((commands << GRID_CONTEXT_HEADING_MASK_SHIFT) as i32)
    });
    let mut plan = UI.with_borrow_mut(|ui| {
        ui.grid_context_commands
            .call(
                &mut ui.store,
                (
                    editable as i32,
                    text_cell as i32,
                    heading,
                    phonetics_visible.map_or(-1, i32::from),
                    i32::from(pivot_value),
                ),
            )
            .expect("build the cell context menu in Wasm")
    });
    std::iter::from_fn(move || {
        let index = (plan & C::INDEX_MASK) as usize;
        let enabled = plan & C::ENABLED != 0;
        plan >>= C::CODE_BITS;
        Some((C::ALL[index.checked_sub(1)?], enabled))
    })
}

pub(super) fn grid_context_label(
    command: crate::ui_abi::GridContextCommand,
    row: bool,
    editable: bool,
) -> &'static str {
    use crate::ui_abi::GridContextCommand;
    static LABELS: [[OnceLock<String>; GridContextCommand::ALL.len()]; 4] =
        [const { [const { OnceLock::new() }; GridContextCommand::ALL.len()] }; 4];
    let context = usize::from(row) * 2 + usize::from(editable);
    LABELS[context][command as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let value = ui
                .grid_context_label
                .call(&mut ui.store, (command as u32, row.into(), editable.into()))
                .expect("read the cell menu label in Wasm");
            ui.text(value)
        })
    })
}

#[test]
fn grid_context_menu_labels_match_axis_and_editability() {
    use crate::ui_abi::GridContextCommand::*;
    assert_eq!(grid_context_label(AutoFit, true, true), "行高を自動調整");
    assert_eq!(grid_context_label(AutoFit, false, true), "列幅を自動調整");
    assert_eq!(
        grid_context_label(Phonetics, false, false),
        "ふりがなを確認"
    );
    assert_eq!(grid_context_label(Phonetics, false, true), "ふりがなを編集");
}

pub(super) fn grid_context_open_allowed(
    kind: Kind,
    chart: bool,
    preview: bool,
    browser: bool,
) -> bool {
    UI.with_borrow_mut(|ui| {
        ui.grid_context_open_allowed
            .call(
                &mut ui.store,
                (
                    document_kind_code(kind),
                    chart.into(),
                    preview.into(),
                    browser.into(),
                ),
            )
            .expect("check grid context availability in Wasm")
            != 0
    })
}

pub(super) fn grid_context_selection_actions(
    (top, left, bottom, right): (u32, u32, u32, u32),
    (row, column): (u32, u32),
    blocked: bool,
    editing: bool,
) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.grid_context_selection_actions
            .call(
                &mut ui.store,
                (
                    top,
                    left,
                    bottom,
                    right,
                    row,
                    column,
                    blocked.into(),
                    editing.into(),
                ),
            )
            .expect("resolve grid context selection in Wasm")
    })
}

pub(super) struct GridContextStyle {
    pub item_height: f32,
    pub text_size: f32,
    pub padding: u16,
    pub item_padding: [u16; 2],
    pub highlight: iced::Color,
}

pub(super) struct SheetFillLayout {
    pub picker_width: u32,
    pub picker_text: u32,
    pub padding: [u16; 2],
    pub field_text: u32,
    pub caption_text: u32,
    pub angle_width: u32,
    pub path_width: u32,
    pub color_width: u32,
}

pub(super) fn sheet_fill_picker(longest_label: usize) -> SheetFillLayout {
    let [low, high, text, side, vertical, angle, path, color] = UI.with_borrow_mut(|ui| {
        ui.sheet_fill_picker
            .call(&mut ui.store, longest_label as u32)
            .expect("lay out the sheet fill picker in Wasm")
            .to_le_bytes()
    });
    SheetFillLayout {
        picker_width: u16::from_le_bytes([low, high]).into(),
        picker_text: text.into(),
        padding: [vertical.into(), side.into()],
        field_text: u32::from(text.saturating_sub(2)),
        caption_text: u32::from(text.saturating_sub(3)),
        angle_width: angle.into(),
        path_width: path.into(),
        color_width: color.into(),
    }
}

pub(super) fn grid_context_style() -> GridContextStyle {
    let [height, text, padding, vertical, horizontal, r, g, b] = UI.with_borrow_mut(|ui| {
        ui.grid_context_style
            .call(&mut ui.store, ())
            .expect("read cell menu style in Wasm")
            .to_le_bytes()
    });
    GridContextStyle {
        item_height: height.into(),
        text_size: text.into(),
        padding: padding.into(),
        item_padding: [vertical.into(), horizontal.into()],
        highlight: iced::Color::from_rgb8(r, g, b),
    }
}

pub(super) fn grid_context_bounds(
    [x, top, bottom]: [f32; 3],
    viewport: iced::Size,
    menu: iced::Size,
) -> (iced::Point, iced::Size) {
    UI.with_borrow_mut(|ui| {
        let horizontal = ui
            .grid_context_horizontal_bounds
            .call(&mut ui.store, (x, viewport.width, menu.width))
            .expect("place the cell context menu horizontally in Wasm");
        let vertical = ui
            .grid_context_vertical_bounds
            .call(&mut ui.store, (top, bottom, viewport.height, menu.height))
            .expect("place the cell context menu vertically in Wasm");
        (
            iced::Point::new(
                f32::from_bits(horizontal as u32),
                f32::from_bits(vertical as u32),
            ),
            iced::Size::new(
                f32::from_bits((horizontal >> 32) as u32),
                f32::from_bits((vertical >> 32) as u32),
            ),
        )
    })
}

pub(super) fn grid_context_key_item(
    commands: &[(crate::ui_abi::GridContextCommand, bool)],
    active: Option<usize>,
    key: u32,
) -> Option<usize> {
    let enabled = commands
        .iter()
        .take(u32::BITS as usize)
        .enumerate()
        .fold(0, |mask, (index, (_, enabled))| {
            mask | (u32::from(*enabled) << index)
        });
    let active = active
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1);
    UI.with_borrow_mut(|ui| {
        ui.grid_context_key_item
            .call(&mut ui.store, (enabled, commands.len() as u32, active, key))
            .expect("choose the next enabled cell menu command in Wasm")
    })
    .try_into()
    .ok()
}

#[test]
fn grid_context_menu_skips_disabled_items_and_wraps() {
    use crate::ui_abi::GridContextCommand::*;
    let commands = [(Edit, false), (Copy, true), (Paste, false), (Clear, true)];
    use crate::ui_abi::{KEY_ARROW_DOWN, KEY_ARROW_UP, KEY_END, KEY_HOME};
    assert_eq!(grid_context_key_item(&commands, Some(3), KEY_HOME), Some(1));
    assert_eq!(grid_context_key_item(&commands, Some(1), KEY_END), Some(3));
    assert_eq!(
        grid_context_key_item(&commands, Some(1), KEY_ARROW_DOWN),
        Some(3)
    );
    assert_eq!(
        grid_context_key_item(&commands, Some(3), KEY_ARROW_DOWN),
        Some(1)
    );
    assert_eq!(
        grid_context_key_item(&commands, Some(1), KEY_ARROW_UP),
        Some(3)
    );
    assert_eq!(grid_context_key_item(&commands, Some(1), 13), Some(1));
    assert_eq!(grid_context_key_item(&commands, Some(2), 13), None);
    assert_eq!(
        grid_context_key_item(&[(Edit, false)], None, KEY_HOME),
        None
    );
    assert_eq!(grid_context_key_item(&[], Some(1), KEY_END), None);
}

pub(super) fn grid_context_reveal_offset(
    index: usize,
    offset: f32,
    viewport_height: f32,
    content_height: f32,
) -> Option<f32> {
    let next = UI.with_borrow_mut(|ui| {
        ui.grid_context_reveal_offset
            .call(
                &mut ui.store,
                (index as u32, offset, viewport_height, content_height),
            )
            .expect("reveal the selected cell context menu item in Wasm")
    });
    (next >= 0.).then_some(next)
}

pub(super) fn grid_reveal_axis(
    target: u32,
    frozen: u32,
    first: u32,
    viewport: f32,
    distance: f64,
    extent: f64,
) -> Option<u32> {
    let offset = UI.with_borrow_mut(|ui| {
        ui.grid_reveal_axis
            .call(
                &mut ui.store,
                (target, frozen, first, viewport, distance, extent),
            )
            .expect("reveal selected grid cell in Wasm")
    });
    (offset != u32::MAX).then_some(offset)
}

#[test]
fn grid_reveal_axis_keeps_frozen_and_visible_cells_in_place() {
    assert_eq!(grid_reveal_axis(2, 2, 8, 100., 0., 20.), None);
    assert_eq!(grid_reveal_axis(3, 2, 8, 0., 0., 20.), Some(2));
    assert_eq!(grid_reveal_axis(10, 2, 8, 100., 80., 20.), None);
    assert_eq!(grid_reveal_axis(10, 2, 8, 100., 81., 20.), Some(9));
    assert_eq!(grid_reveal_axis(10, 2, 8, 100., 100., 0.), Some(9));
    assert_eq!(grid_reveal_axis(10, 2, 8, 0., 100., 20.), None);
    assert_eq!(grid_reveal_axis(8, 2, 8, 100., 0., 120.), None);
}

pub(super) fn grid_neighbor_span(
    first: u32,
    last: u32,
    limit: u32,
    backwards: bool,
) -> Option<std::ops::RangeInclusive<u32>> {
    let span = UI.with_borrow_mut(|ui| {
        ui.grid_neighbor_span
            .call(&mut ui.store, (first, last, limit, backwards.into()))
            .expect("bound cell navigation in Wasm")
    });
    (span != 0).then_some(span as u32..=(span >> 32) as u32)
}

#[test]
fn grid_neighbor_span_excludes_the_entire_merged_cell() {
    assert_eq!(grid_neighbor_span(3, 6, 10, false), Some(7..=10));
    assert_eq!(grid_neighbor_span(3, 6, 10, true), Some(1..=2));
    assert_eq!(grid_neighbor_span(1, 3, 10, true), None);
    assert_eq!(grid_neighbor_span(7, 10, 10, false), None);
}

pub(super) fn grid_commit_navigation(
    mode: u32,
    composing: bool,
    inline: bool,
    tab_allowed: bool,
) -> Option<((i32, i32), bool)> {
    let [allowed, row, column, focus] = UI.with_borrow_mut(|ui| {
        ui.grid_commit_navigation
            .call(
                &mut ui.store,
                (mode, composing.into(), inline.into(), tab_allowed.into()),
            )
            .expect("choose cell commit navigation in Wasm")
            .to_le_bytes()
    });
    (allowed != 0).then_some(((i32::from(row as i8), i32::from(column as i8)), focus != 0))
}

pub(super) fn grid_cell_click_matches(
    previous: iced::Point,
    current: iced::Point,
    elapsed: std::time::Duration,
    same_cell: bool,
) -> bool {
    let elapsed = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
    UI.with_borrow_mut(|ui| {
        ui.grid_cell_click_matches
            .call(
                &mut ui.store,
                (
                    current.x - previous.x,
                    current.y - previous.y,
                    elapsed,
                    same_cell.into(),
                ),
            )
            .expect("identify grid cell double click in Wasm")
            != 0
    })
}

pub(super) fn grid_cell_drag_update(previous_hit: bool, leaves_click: bool) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.grid_cell_drag_update
            .call(&mut ui.store, (previous_hit.into(), leaves_click.into()))
            .expect("resolve cell selection drag in Wasm")
    })
}

pub(super) fn grid_cell_release(same_cell: bool, edit_on_release: bool) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.grid_cell_release
            .call(&mut ui.store, (same_cell.into(), edit_on_release.into()))
            .expect("finish grid cell selection in Wasm")
    })
}

pub(super) fn grid_pointer(
    event: GridPointerEvent,
    target: GridTarget,
    dragging: bool,
    shift: bool,
    formula: bool,
    command: bool,
) -> (GridPointerAction, bool) {
    use crate::ui_abi::{GRID_POINTER_DRAGGING, GRID_POINTER_FORMULA, GRID_POINTER_SHIFT};
    let context = i32::from(dragging) * GRID_POINTER_DRAGGING
        | i32::from(shift) * GRID_POINTER_SHIFT
        | i32::from(formula) * GRID_POINTER_FORMULA
        | i32::from(command) * crate::ui_abi::GRID_POINTER_COMMAND;
    let [action, dragging, _, _] = UI.with_borrow_mut(|ui| {
        ui.grid_pointer
            .call(
                &mut ui.store,
                (event as i32, target as i32, context),
            )
            .expect("handle grid pointer event in Wasm")
            .to_le_bytes()
    });
    use GridPointerAction::*;
    (
        [
            None,
            SelectCell,
            ExtendSelection,
            SelectDrawing,
            FinishSelection,
            ToggleOutline,
            SelectPreviewPage,
            BeginPageBreakDrag,
            UpdatePageBreakDrag,
            FinishPageBreakDrag,
            CancelPageBreakDrag,
            CapturePageBreakDrag,
            ShiftSelectCell,
            SelectFormulaCell,
            AppendFormulaCell,
            AddSelection,
        ][usize::from(action)],
        dragging != 0,
    )
}

pub(super) fn preview_wheel(
    scroll: Option<crate::ui_abi::PreviewScroll>,
    delta: iced::mouse::ScrollDelta,
    remainder: &mut f32,
) -> i32 {
    let (x, y, pixels) = match delta {
        iced::mouse::ScrollDelta::Lines { x, y } => (x, y, 0),
        iced::mouse::ScrollDelta::Pixels { x, y } => (x, y, 1),
    };
    let result = UI.with_borrow_mut(|ui| {
        let mode = scroll.unwrap_or(crate::ui_abi::PreviewScroll::None) as u32;
        ui.preview_wheel
            .call(
                &mut ui.store,
                (x, y, *remainder, pixels, mode, scroll.is_none().into()),
            )
            .expect("handle preview wheel in Wasm")
    });
    *remainder = f32::from_bits((result >> 32) as u32);
    result as i32
}

pub(super) fn preview_zoom_step(zoom: u32, displayed_scale: f32, wheel: i32) -> Option<u32> {
    let zoom = UI.with_borrow_mut(|ui| {
        ui.preview_zoom_step
            .call(&mut ui.store, (zoom, displayed_scale, wheel))
            .expect("step preview zoom in Wasm")
    });
    (zoom != 0).then_some(zoom)
}

pub(super) fn ui_scale_step(current: i32, steps: i32) -> usize {
    UI.with_borrow_mut(|ui| {
        ui.ui_scale_step
            .call(&mut ui.store, (current, steps))
            .expect("step interface scale in Wasm")
    }) as usize
}

pub(super) fn grid_address_width(address: &str) -> f32 {
    UI.with_borrow_mut(|ui| {
        ui.grid_address_width
            .call(&mut ui.store, u32::try_from(address.len()).unwrap_or(u32::MAX))
            .expect("size the spreadsheet address field in Wasm") as f32
    })
}

pub(super) fn grid_held_selection_step(step: i32, held_ms: u32, horizontal: bool) -> i32 {
    if step == 0 {
        return 0;
    }
    UI.with_borrow_mut(|ui| {
        ui.grid_held_selection_step
            .call(&mut ui.store, (step, held_ms, horizontal.into()))
            .expect("scale held selection scroll in Wasm")
    })
}

pub(super) fn grid_drag_edge(position: f32, start: f32, end: f32, reversed: bool) -> (f32, i32) {
    let result = UI.with_borrow_mut(|ui| {
        ui.grid_drag_edge
            .call(&mut ui.store, (position, start, end, reversed.into()))
            .expect("resolve grid drag at viewport edge in Wasm")
    });
    (f32::from_bits(result as u32), (result >> 32) as i32)
}

pub(super) fn grid_frozen_drag_step(
    step: i32,
    index: u32,
    frozen: u32,
    position: f32,
    start: f32,
    end: f32,
) -> i32 {
    UI.with_borrow_mut(|ui| {
        ui.grid_frozen_drag_step
            .call(&mut ui.store, (step, index, frozen, position, start, end))
            .expect("resolve frozen grid drag in Wasm")
    })
}

#[test]
fn frozen_drag_step_uses_pane_and_pointer_edges() {
    assert_eq!(grid_frozen_drag_step(2, 4, 3, 21., 20., 100.), 2);
    assert_eq!(grid_frozen_drag_step(-2, 3, 3, 20., 20., 100.), 0);
    assert_eq!(grid_frozen_drag_step(-2, 3, 3, 100., 20., 100.), -2);
    assert_eq!(grid_frozen_drag_step(2, 3, 3, 100., 20., 100.), 0);
}

pub(super) fn grid_clamp_drag_point(
    position: iced::Point,
    horizontal: (f32, f32),
    vertical: (f32, f32),
) -> Option<iced::Point> {
    let packed = UI.with_borrow_mut(|ui| {
        ui.grid_clamp_drag_point
            .call(
                &mut ui.store,
                (
                    position.x,
                    position.y,
                    horizontal.0,
                    horizontal.1,
                    vertical.0,
                    vertical.1,
                ),
            )
            .expect("Wasm grid drag point")
    });
    (packed != u64::MAX).then(|| {
        iced::Point::new(
            f32::from_bits(packed as u32),
            f32::from_bits((packed >> 32) as u32),
        )
    })
}

#[test]
fn grid_drag_point_respects_exclusive_trailing_edges() {
    use iced::Point;
    let horizontal = (32., 250.);
    let vertical = (20., 170.);
    assert_eq!(
        grid_clamp_drag_point(Point::new(-1., 200.), horizontal, vertical),
        Some(Point::new(32., 170.0_f32.next_down())),
    );
    assert_eq!(
        grid_clamp_drag_point(Point::new(250., 40.), horizontal, vertical),
        Some(Point::new(250.0_f32.next_down(), 40.)),
    );
    assert_eq!(
        grid_clamp_drag_point(Point::new(0., 0.), (32., 32.), vertical),
        None,
    );
}

pub(super) fn grid_edge_scroll_progress(
    (rows, columns): (i32, i32),
    (previous_rows, previous_columns): (i32, i32),
    origin: (Option<u32>, u32),
    previous_origin: (Option<u32>, u32),
) -> (i32, i32) {
    let pack_origin = |(row, column): (Option<u32>, u32)| {
        // The grid is one-based, so zero represents the absence of a scrollable row.
        u64::from(row.unwrap_or_default()) | (u64::from(column) << 32)
    };
    let result = UI.with_borrow_mut(|ui| {
        ui.grid_edge_scroll_progress
            .call(
                &mut ui.store,
                (
                    rows,
                    columns,
                    previous_rows,
                    previous_columns,
                    pack_origin(origin),
                    pack_origin(previous_origin),
                ),
            )
            .expect("resolve grid edge scroll progress in Wasm")
    });
    (result as i32, (result >> 32) as i32)
}

#[test]
fn grid_edge_scroll_progress_only_stops_the_blocked_axis() {
    let previous = (Some(10), 4);
    assert_eq!(
        grid_edge_scroll_progress((2, -1), (1, -1), (Some(10), 3), previous),
        (0, -1)
    );
    assert_eq!(
        grid_edge_scroll_progress((-2, -1), (1, -1), previous, previous),
        (-2, 0)
    );
    assert_eq!(
        grid_edge_scroll_progress((1, 1), (1, 1), (None, 4), (None, 4)),
        (0, 0)
    );
}

pub(super) fn grid_break_hit(
    [x, y]: [f32; 2],
    guides: impl IntoIterator<Item = (super::print_breaks::BreakGuide, [[f32; 2]; 2])>,
) -> Option<super::print_breaks::BreakGuide> {
    let mut guides = guides.into_iter();
    let mut batch = Vec::with_capacity(GRID_AXIS_CAPACITY);
    let mut bytes = [0; GRID_AXIS_CAPACITY * 24];
    let mut rank = u64::MAX;
    let mut best = None;
    loop {
        batch.clear();
        batch.extend(guides.by_ref().take(GRID_AXIS_CAPACITY));
        if batch.is_empty() {
            return best;
        }
        for (record, (guide, line)) in bytes.chunks_exact_mut(24).zip(&batch) {
            let [[x1, y1], [x2, y2]] = *line;
            let flags = u32::from(guide.column) | (u32::from(guide.automatic) << 1);
            let span = guide
                .span
                .map_or(u32::MAX, |(first, last)| last.saturating_sub(first));
            let words = [
                x1.to_bits(),
                y1.to_bits(),
                x2.to_bits(),
                y2.to_bits(),
                flags,
                span,
            ];
            for (word, value) in record.chunks_exact_mut(4).zip(words) {
                word.copy_from_slice(&value.to_le_bytes());
            }
        }
        let hit = UI.with_borrow_mut(|ui| {
            ui.memory
                .write(
                    &mut ui.store,
                    ui.grid_break_hits_buffer,
                    &bytes[..batch.len() * 24],
                )
                .expect("send print break guides to Wasm");
            ui.grid_break_hits
                .call(&mut ui.store, (batch.len() as u32, x, y, rank))
                .expect("hit-test print break guides in Wasm")
        });
        if hit != u64::MAX {
            best = Some(batch[(hit & 63) as usize].0);
            rank = hit & !63;
        }
    }
}

pub(super) fn grid_page_label_hit(point: iced::Point, [x, y]: [f32; 2], width: f32) -> bool {
    UI.with_borrow_mut(|ui| {
        ui.grid_page_label_hit
            .call(&mut ui.store, (point.x, point.y, x, y, width))
            .expect("hit-test print page number in Wasm")
            != 0
    })
}

pub(super) fn grid_page_label_center(
    [left, top, right, bottom]: [f32; 4],
    width: f32,
) -> Option<[f32; 2]> {
    let center = UI.with_borrow_mut(|ui| {
        ui.grid_page_label_center
            .call(&mut ui.store, (left, top, right, bottom, width))
            .expect("place print page number in Wasm")
    });
    (center != u64::MAX).then(|| {
        [
            f32::from_bits(center as u32),
            f32::from_bits((center >> 32) as u32),
        ]
    })
}

#[test]
fn page_label_geometry_requires_space_and_excludes_the_trailing_edges() {
    let center = grid_page_label_center([10., 20., 46., 42.], 32.).unwrap();
    assert_eq!(center, [28., 31.]);
    assert!(grid_page_label_center([10., 20., 45., 42.], 32.).is_none());
    assert!(grid_page_label_hit(iced::Point::new(12., 22.), center, 32.));
    assert!(!grid_page_label_hit(
        iced::Point::new(44., 31.),
        center,
        32.
    ));
    assert!(!grid_page_label_hit(
        iced::Point::new(28., 40.),
        center,
        32.
    ));
}

pub(super) fn grid_break_drop(
    from: u32,
    to: Option<u32>,
    automatic: bool,
    has_span: bool,
    multiple_areas: bool,
) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.grid_break_drop
            .call(
                &mut ui.store,
                (
                    from,
                    to.unwrap_or(0),
                    automatic.into(),
                    has_span.into(),
                    multiple_areas.into(),
                ),
            )
            .expect("choose page break drop action in Wasm")
    })
}

pub(super) fn grid_break_drag_target_allowed(
    coordinate: f32,
    origin: f32,
    viewport: &std::ops::RangeInclusive<f32>,
    viewport_scrolled: bool,
) -> bool {
    UI.with_borrow_mut(|ui| {
        ui.grid_break_drag_target_allowed
            .call(
                &mut ui.store,
                (
                    coordinate,
                    origin,
                    *viewport.start(),
                    *viewport.end(),
                    i32::from(viewport_scrolled),
                ),
            )
            .expect("check page break drag target in Wasm")
            != 0
    })
}

pub(super) fn grid_break_drag_scroll(
    position: f32,
    origin: f32,
    start: f32,
    end: f32,
    reversed: bool,
) -> i32 {
    UI.with_borrow_mut(|ui| {
        ui.grid_break_drag_scroll
            .call(
                &mut ui.store,
                (position, origin, start, end, reversed.into()),
            )
            .expect("handle grid edge scrolling in Wasm")
    })
}

pub(super) fn sheet_scroll_thumb(
    offset: u32,
    maximum: u32,
    length: f32,
    reversed: bool,
) -> (f32, f32) {
    let value = UI.with_borrow_mut(|ui| {
        ui.sheet_scroll_thumb
            .call(&mut ui.store, (offset, maximum, length, reversed.into()))
            .expect("position the sheet scrollbar thumb in Wasm")
    });
    (
        f32::from_bits(value as u32),
        f32::from_bits((value >> 32) as u32),
    )
}

pub(super) fn sheet_scroll_track(position: f32, start: f32, size: f32, reversed: bool) -> i32 {
    UI.with_borrow_mut(|ui| {
        ui.sheet_scroll_track
            .call(&mut ui.store, (position, start, size, reversed.into()))
            .expect("page the sheet scrollbar track in Wasm")
    })
}

pub(super) fn sheet_scroll_seek(
    coordinate: f32,
    grab: f32,
    travel: f32,
    maximum: u32,
    reversed: bool,
) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.sheet_scroll_seek
            .call(
                &mut ui.store,
                (coordinate, grab, travel, maximum, reversed.into()),
            )
            .expect("resolve the sheet scrollbar position in Wasm")
    })
}

#[derive(Default)]
pub(super) struct GridWheelState {
    remainder: [f32; 2],
    mode: Option<(i32, i32, bool)>,
    last_event: Option<std::time::Instant>,
}

#[derive(Clone, Copy)]
pub(super) enum GridWheelMode {
    Scroll,
    Horizontal,
    Zoom,
    RowScrollbar,
    ColumnScrollbar,
}

pub(super) fn grid_wheel_columns(step: i32, space: f32, [a, b, c]: [f32; 3]) -> i32 {
    UI.with_borrow_mut(|ui| {
        ui.grid_wheel_columns
            .call(&mut ui.store, (step, space, a, b, c))
            .expect("grid wheel columns")
    })
}

pub(super) fn grid_wheel_axes(
    delta: iced::mouse::ScrollDelta,
    state: &mut GridWheelState,
    mode: GridWheelMode,
    rtl: bool,
) -> [i32; 2] {
    let (x, y, pixels) = match delta {
        iced::mouse::ScrollDelta::Lines { x, y } => (x, y, 0),
        iced::mouse::ScrollDelta::Pixels { x, y } => (x, y, 1),
    };
    let wheel_mode = match mode {
        GridWheelMode::Scroll => 0,
        GridWheelMode::Horizontal => crate::ui_abi::GRID_WHEEL_HORIZONTAL,
        GridWheelMode::Zoom => crate::ui_abi::GRID_WHEEL_ZOOM,
        GridWheelMode::RowScrollbar => crate::ui_abi::GRID_WHEEL_ROW_SCROLLBAR,
        GridWheelMode::ColumnScrollbar => crate::ui_abi::GRID_WHEEL_COLUMN_SCROLLBAR,
    };
    let mode = Some((pixels, wheel_mode, rtl));
    if state.mode != mode {
        state.remainder = [0.; 2];
        state.mode = mode;
    }
    let now = std::time::Instant::now();
    let idle_ms = state
        .last_event
        .replace(now)
        .map_or(0., |last| now.duration_since(last).as_secs_f32() * 1000.);
    UI.with_borrow_mut(|ui| {
        let result = ui
            .grid_wheel_axes
            .call(
                &mut ui.store,
                (
                    x,
                    y,
                    state.remainder[0],
                    state.remainder[1],
                    pixels,
                    wheel_mode,
                    rtl.into(),
                    idle_ms,
                ),
            )
            .expect("handle grid wheel in Wasm");
        let (words, trailing) = ui.bytes(result).as_chunks::<4>();
        assert!(trailing.is_empty());
        let [columns, rows, horizontal, vertical] = words else {
            panic!("invalid grid wheel result from Wasm");
        };
        state.remainder = [
            f32::from_le_bytes(*horizontal),
            f32::from_le_bytes(*vertical),
        ];
        [i32::from_le_bytes(*columns), i32::from_le_bytes(*rows)]
    })
}

fn write_grid_axis_batch(ui: &mut UiRuntime, buffer: &mut [u8], batch: &[(u32, f32, f32)]) {
    let bytes = &mut buffer[..batch.len() * 12];
    for (record, &(index, start, extent)) in bytes.chunks_exact_mut(12).zip(batch) {
        record[..4].copy_from_slice(&index.to_le_bytes());
        record[4..8].copy_from_slice(&start.to_le_bytes());
        record[8..].copy_from_slice(&extent.to_le_bytes());
    }
    ui.memory
        .write(&mut ui.store, ui.grid_break_axis_buffer, bytes)
        .expect("send visible grid coordinates to Wasm");
}

pub(super) fn grid_resize_boundary(
    axis: &[(u32, f32, f32)],
    coordinate: f32,
    low: f32,
    high: f32,
    reversed: bool,
) -> Option<u32> {
    UI.with_borrow_mut(|ui| {
        let mut buffer = [0; GRID_AXIS_CAPACITY * 12];
        let mut best = 0;
        for batch in axis.chunks(GRID_AXIS_CAPACITY) {
            write_grid_axis_batch(ui, &mut buffer, batch);
            best = ui
                .grid_resize_boundary
                .call(
                    &mut ui.store,
                    (
                        batch.len() as u32,
                        coordinate,
                        low,
                        high,
                        reversed.into(),
                        best,
                    ),
                )
                .expect("find sheet resize boundary in Wasm");
        }
        (best != 0).then_some(best as u32)
    })
}

#[derive(Debug, PartialEq)]
pub(super) struct GridHeadingGeometry {
    pub row_width: f32,
    pub column_height: f32,
    pub width: f32,
    pub height: f32,
}

pub(super) fn grid_heading_geometry(
    last_row: Option<u32>,
    show_headings: bool,
    row_outline: bool,
    column_outline: bool,
) -> GridHeadingGeometry {
    let [row_width, column_height, width, height] = UI.with_borrow_mut(|ui| {
        ui.grid_heading_geometry
            .call(
                &mut ui.store,
                (
                    last_row.unwrap_or_default(),
                    show_headings.into(),
                    row_outline.into(),
                    column_outline.into(),
                ),
            )
            .expect("measure sheet headings in Wasm")
            .to_le_bytes()
            .map(f32::from)
    });
    GridHeadingGeometry {
        row_width,
        column_height,
        width,
        height,
    }
}

#[test]
fn grid_heading_geometry_includes_outlines_and_wide_row_numbers() {
    assert_eq!(
        grid_heading_geometry(Some(999_999), true, true, false),
        GridHeadingGeometry {
            row_width: 44.,
            column_height: 30.,
            width: 60.,
            height: 30.
        }
    );
    assert_eq!(
        grid_heading_geometry(Some(1_000_000), true, false, true),
        GridHeadingGeometry {
            row_width: 54.,
            column_height: 30.,
            width: 54.,
            height: 44.
        }
    );
    assert_eq!(
        grid_heading_geometry(None, false, true, true),
        GridHeadingGeometry {
            row_width: 0.,
            column_height: 0.,
            width: 0.,
            height: 0.
        }
    );
}

pub(super) fn grid_heading_region(
    point: iced::Point,
    corner: iced::Rectangle,
    [left, top, right]: [f32; 3],
) -> Option<crate::sheet_edit::Axis> {
    let region = UI.with_borrow_mut(|ui| {
        ui.grid_heading_region
            .call(
                &mut ui.store,
                (
                    point.x,
                    point.y,
                    corner.x,
                    corner.width,
                    top,
                    left,
                    right,
                    corner.height,
                ),
            )
            .expect("identify grid heading region in Wasm")
    });
    match region {
        1 => Some(crate::sheet_edit::Axis::Row),
        2 => Some(crate::sheet_edit::Axis::Column),
        _ => None,
    }
}

pub(super) fn grid_drag_heading(
    axis: &[(u32, f32, f32)],
    coordinate: f32,
    nearest: bool,
) -> Option<u32> {
    UI.with_borrow_mut(|ui| {
        let mut buffer = [0; GRID_AXIS_CAPACITY * 12];
        let mut best = 0;
        for batch in axis.chunks(GRID_AXIS_CAPACITY) {
            write_grid_axis_batch(ui, &mut buffer, batch);
            best = ui
                .grid_drag_heading
                .call(
                    &mut ui.store,
                    (batch.len() as u32, coordinate, best, nearest.into()),
                )
                .expect("find drag selection heading in Wasm");
            if f32::from_bits((best >> 32) as u32) < 0. {
                break;
            }
        }
        (best != 0).then_some(best as u32)
    })
}

pub(super) fn grid_heading_drag_actions(
    index: u32,
    previous: Option<u32>,
    step: i32,
    release: bool,
) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.grid_heading_drag_actions
            .call(
                &mut ui.store,
                (index, previous.unwrap_or(0), step, release.into()),
            )
            .expect("resolve heading drag actions in Wasm")
    })
}

#[test]
fn resize_boundary_prefers_nearest_visible_edge_across_batches() {
    let axis: Vec<_> = (1..=70)
        .map(|index| (index, (index - 1) as f32 * 4., 4.))
        .collect();
    assert_eq!(
        grid_resize_boundary(&axis, 258.5, 0., 280., false),
        Some(65)
    );
    assert_eq!(grid_resize_boundary(&axis, 258., 0., 280., false), Some(64));
    assert_eq!(grid_resize_boundary(&axis, 258.5, 0., 280., true), Some(66));
    assert_eq!(grid_resize_boundary(&axis, 0., 0., 280., true), None);
}

#[test]
fn grid_drag_heading_prefers_direct_hits_and_crosses_batch_boundaries() {
    use crate::ui_abi::{
        GRID_HEADING_DRAG_SCROLL, GRID_HEADING_DRAG_TRACK, GRID_HEADING_DRAG_UPDATE,
    };
    let headings: Vec<_> = (1..=70)
        .map(|index| (index, (index - 1) as f32 * 10., 10.))
        .collect();
    assert_eq!(grid_drag_heading(&headings, 640., false), Some(65));
    assert_eq!(grid_drag_heading(&headings, 750., true), Some(70));
    assert_eq!(grid_drag_heading(&headings, 750., false), None);
    assert_eq!(
        grid_drag_heading(&[(2, 20., 10.), (1, 0., 10.)], 15., true),
        Some(2)
    );
    assert_eq!(grid_drag_heading(&[], 0., true), None);
    assert_eq!(
        grid_heading_drag_actions(2, Some(2), 0, false),
        GRID_HEADING_DRAG_TRACK
    );
    assert_eq!(
        grid_heading_drag_actions(2, Some(1), 0, false),
        GRID_HEADING_DRAG_TRACK | GRID_HEADING_DRAG_UPDATE
    );
    assert_eq!(
        grid_heading_drag_actions(2, Some(2), -1, false),
        GRID_HEADING_DRAG_SCROLL | GRID_HEADING_DRAG_UPDATE
    );
    assert_eq!(
        grid_heading_drag_actions(2, Some(2), -1, true),
        GRID_HEADING_DRAG_UPDATE
    );
}

pub(super) fn grid_break_boundary(
    axis: &[(u32, f32, f32)],
    reversed: bool,
    coordinate: f32,
    bounds: std::ops::RangeInclusive<f32>,
    anchor_limit: u32,
) -> Option<(u32, f32)> {
    UI.with_borrow_mut(|ui| {
        let mut buffer = [0; GRID_AXIS_CAPACITY * 12];
        let mut best = 0;
        for batch in axis.chunks(GRID_AXIS_CAPACITY) {
            write_grid_axis_batch(ui, &mut buffer, batch);
            best = ui
                .grid_break_boundary
                .call(
                    &mut ui.store,
                    (
                        batch.len() as u32,
                        reversed.into(),
                        coordinate,
                        *bounds.start(),
                        *bounds.end(),
                        anchor_limit,
                        best,
                    ),
                )
                .expect("snap to a visible grid boundary in Wasm");
        }
        (best != 0).then(|| (best as u32, f32::from_bits((best >> 32) as u32)))
    })
}

#[test]
fn grid_zoom_wheel_accumulates_small_vertical_deltas() {
    use GridWheelMode::Zoom;
    use iced::mouse::ScrollDelta::{Lines, Pixels};

    let mut state = GridWheelState::default();
    let mut axes = |delta| grid_wheel_axes(delta, &mut state, Zoom, false);
    assert_eq!(axes(Lines { x: 2., y: 1. }), [0, 0]);
    for expected in [0, 0, 0, -1] {
        assert_eq!(axes(Lines { x: 0., y: 0.25 }), [0, expected]);
    }
    assert_eq!(axes(Pixels { x: 0., y: -16. }), [0, 0]);
    assert_eq!(axes(Pixels { x: 0., y: -24. }), [0, 1]);
    assert_eq!(axes(Lines { x: 0., y: -1. }), [0, 1]);
}

#[test]
fn a_new_grid_wheel_gesture_discards_leftover_movement() {
    use iced::mouse::ScrollDelta::Pixels;
    use std::time::{Duration, Instant};

    let mut state = GridWheelState::default();
    assert_eq!(
        grid_wheel_axes(
            Pixels { x: 31., y: -9. },
            &mut state,
            GridWheelMode::Scroll,
            false,
        ),
        [0, 0]
    );
    state.last_event = Some(Instant::now() - Duration::from_secs(1));
    assert_eq!(
        grid_wheel_axes(
            Pixels { x: 2., y: -2. },
            &mut state,
            GridWheelMode::Scroll,
            false,
        ),
        [0, 0]
    );
    assert_eq!(state.remainder, [2., -2.]);
}

pub(super) fn grid_axis(
    entries: impl Iterator<Item = (u32, f32)>,
    offset: f32,
    limit: f32,
    origin: f32,
    rtl: bool,
) -> Vec<(u32, f32, f32)> {
    let mut visible = Vec::new();
    project_grid_axis(
        entries,
        offset,
        limit,
        origin,
        rtl,
        f32::NAN,
        Some(&mut visible),
    );
    visible
}

pub(super) fn grid_axis_hit(
    entries: impl Iterator<Item = (u32, f32)>,
    offset: f32,
    limit: f32,
    origin: f32,
    rtl: bool,
    pointer: f32,
) -> Option<u32> {
    project_grid_axis(entries, offset, limit, origin, rtl, pointer, None)
}

#[test]
fn grid_axis_hit_has_no_gap_between_fractional_cells() {
    let entries = [(1, 20.8), (2, 1.1), (3, 30.)];
    for (rtl, expected) in [(false, [2, 3]), (true, [3, 2])] {
        let origin = if rtl { 100. } else { 42. };
        let edge = if rtl {
            origin - (20.8_f32 + 1.1)
        } else {
            origin + (20.8_f32 + 1.1)
        };
        let hit = |point| grid_axis_hit(entries.into_iter(), 0., 100., origin, rtl, point);
        assert_eq!(hit(edge.next_down()), Some(expected[0]));
        assert_eq!(hit(edge), Some(expected[1]));
    }
}

fn project_grid_axis(
    mut entries: impl Iterator<Item = (u32, f32)>,
    mut offset: f32,
    limit: f32,
    origin: f32,
    rtl: bool,
    pointer: f32,
    mut visible: Option<&mut Vec<(u32, f32, f32)>>,
) -> Option<u32> {
    let mut ids = [0; GRID_AXIS_CAPACITY];
    let mut buffer = [0; GRID_AXIS_CAPACITY * 8];
    UI.with_borrow_mut(|ui| {
        while offset < limit {
            let mut count = 0;
            for ((slot, record), (id, extent)) in ids
                .iter_mut()
                .zip(buffer.chunks_exact_mut(8))
                .zip(entries.by_ref())
            {
                *slot = id;
                record[..4].copy_from_slice(&extent.to_le_bytes());
                count += 1;
            }
            if count == 0 {
                break;
            }
            ui.memory
                .write(&mut ui.store, ui.grid_axis_buffer, &buffer[..count * 8])
                .expect("write Wasm grid axis input");
            let result = ui
                .grid_axis
                .call(
                    &mut ui.store,
                    (count as u32, offset, limit, origin, rtl.into(), pointer),
                )
                .expect("project grid axis in Wasm");
            offset = f32::from_bits((result >> 32) as u32);
            let hit = ((result >> 8) & 0xff) as usize;
            if hit != 0 {
                return Some(ids[hit - 1]);
            }
            let processed = (result & 0xff) as usize;
            if let Some(visible) = visible.as_deref_mut() {
                ui.memory
                    .read(&ui.store, ui.grid_axis_buffer, &mut buffer[..processed * 8])
                    .expect("read Wasm grid axis output");
                for (&id, record) in ids.iter().zip(buffer[..processed * 8].chunks_exact(8)) {
                    let extent = f32::from_le_bytes(record[..4].try_into().unwrap());
                    let position = f32::from_le_bytes(record[4..].try_into().unwrap());
                    if extent > 0. {
                        visible.push((id, position, extent));
                    }
                }
            }
            if processed < count {
                break;
            }
        }
        None
    })
}

pub(super) struct WorkspaceLayout {
    pub pane: WorkspacePane,
    pub status_height: u32,
    pub status_text_size: u32,
    pub status_padding: u16,
    pub status_items: [u8; 4],
}

pub(super) fn workspace_layout(
    kind: Kind,
    files: bool,
    preview: bool,
    notes: bool,
    notes_editable: bool,
    slide_canvas: bool,
) -> WorkspaceLayout {
    let flags = (i32::from(files) * WORKSPACE_FILES)
        | (i32::from(preview) * WORKSPACE_PREVIEW)
        | (i32::from(notes) * WORKSPACE_NOTES)
        | (i32::from(notes_editable) * WORKSPACE_NOTES_EDITABLE)
        | (i32::from(slide_canvas) * crate::ui_abi::WORKSPACE_SLIDE_CANVAS);
    let [
        pane,
        height,
        text_size,
        padding,
        first,
        second,
        third,
        fourth,
    ] = UI.with_borrow_mut(|ui| {
        ui.workspace
            .call(&mut ui.store, (document_kind_code(kind), flags))
            .expect("build desktop workspace layout in Wasm")
            .to_le_bytes()
    });
    WorkspaceLayout {
        pane: WorkspacePane::from_code(pane),
        status_height: height.into(),
        status_text_size: text_size.into(),
        status_padding: padding.into(),
        status_items: [first, second, third, fourth],
    }
}

pub(super) fn workspace_accessories(kind: Kind, state: u32) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.workspace_accessories
            .call(&mut ui.store, (document_kind_code(kind), state))
            .expect("select workspace accessories in Wasm")
    })
}

pub(super) struct PrintWarningPanel {
    pub warning: String,
    pub preview: String,
    pub settings: String,
    pub size: u32,
    pub spacing: u32,
    pub padding: [f32; 2],
    pub background: [u8; 3],
}

pub(super) fn print_warning_panel() -> &'static PrintWarningPanel {
    static PANEL: OnceLock<PrintWarningPanel> = OnceLock::new();
    PANEL.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let mut field = |id| {
                ui.print_warning_panel
                    .call(&mut ui.store, id)
                    .expect("read print warning panel in Wasm")
            };
            let [size, spacing, vertical, horizontal, red, green, blue, _] = field(0).to_le_bytes();
            let [warning, preview, settings] = [1, 2, 3].map(field);
            PrintWarningPanel {
                warning: ui.text(warning),
                preview: ui.text(preview),
                settings: ui.text(settings),
                size: size.into(),
                spacing: spacing.into(),
                padding: [vertical.into(), horizontal.into()],
                background: [red, green, blue],
            }
        })
    })
}

pub(super) struct CloseConfirmation {
    pub prompt: String,
    pub buttons: [(u8, bool, String); 3],
    pub prompt_size: u32,
    pub button_size: u32,
    pub spacing: u32,
    pub padding: [f32; 2],
}

pub(super) fn close_confirmation() -> &'static CloseConfirmation {
    use crate::ui_abi::CLOSE_DANGER;
    static PLAN: OnceLock<CloseConfirmation> = OnceLock::new();
    PLAN.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [
                prompt_size,
                button_size,
                spacing,
                vertical,
                horizontal,
                a,
                b,
                c,
            ] = ui
                .close_confirmation_layout
                .call(&mut ui.store, ())
                .expect("read close confirmation layout in Wasm")
                .to_le_bytes();
            let mut label = |index: u8| {
                let descriptor = ui
                    .close_confirmation
                    .call(&mut ui.store, index.into())
                    .expect("read close confirmation in Wasm");
                ui.text(descriptor)
            };
            CloseConfirmation {
                prompt: label(0),
                buttons: [a, b, c].map(|button| {
                    let action = button & !CLOSE_DANGER;
                    (action, button & CLOSE_DANGER != 0, label(action))
                }),
                prompt_size: prompt_size.into(),
                button_size: button_size.into(),
                spacing: spacing.into(),
                padding: [vertical.into(), horizontal.into()],
            }
        })
    })
}

pub(super) fn workspace_regions(
    accessories: u32,
    closing: bool,
    warnings: bool,
) -> impl Iterator<Item = usize> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.workspace_regions
            .call(
                &mut ui.store,
                (accessories, closing.into(), warnings.into()),
            )
            .expect("compose workspace regions in Wasm")
    });
    ordered_codes(plan.into()).map(|code| code as usize)
}

pub(super) struct SlideWorkspaceLayout {
    pub title_size: u32,
    pub body_size: u32,
    pub title_padding: [f32; 2],
    pub body_padding: [f32; 2],
    pub spacing: u32,
    pub editable: bool,
}

pub(super) fn slide_workspace_layout(
    pane: WorkspacePane,
    has_slide: bool,
    read_only: bool,
) -> SlideWorkspaceLayout {
    let [
        title,
        body,
        title_y,
        title_x,
        body_y,
        body_x,
        spacing,
        editable,
    ] = UI.with_borrow_mut(|ui| {
        ui.slide_workspace_layout
            .call(
                &mut ui.store,
                (pane as u32, u32::from(has_slide), u32::from(read_only)),
            )
            .expect("read slide workspace layout in Wasm")
            .to_le_bytes()
    });
    SlideWorkspaceLayout {
        title_size: title.into(),
        body_size: body.into(),
        title_padding: [title_y.into(), title_x.into()],
        body_padding: [body_y.into(), body_x.into()],
        spacing: spacing.into(),
        editable: editable != 0,
    }
}

pub(super) struct SlideWorkspaceLabels {
    pub title: String,
    pub notes: String,
    pub read_only_notes: String,
    pub empty_notes: String,
    pub empty_slide: String,
    pub canvas: String,
    pub edit_text: String,
}

pub(super) fn slide_edit_preview(size: iced::Size) -> (f32, u16, bool) {
    let [edit, preview, spacing, visible] = UI.with_borrow_mut(|ui| {
        ui.slide_edit_preview.call(&mut ui.store, (size.width, size.height))
            .expect("read slide editor split in Wasm").to_le_bytes()
    });
    (f32::from(edit) / f32::from(edit + preview), u16::from(spacing), visible != 0)
}

pub(super) fn slide_notes_portions() -> (u16, u16) {
    let packed = UI.with_borrow_mut(|ui| {
        ui.slide_notes_portions
            .call(&mut ui.store, ())
            .expect("read slide notes workspace proportions in Wasm")
    });
    (packed as u16, (packed >> 16) as u16)
}

pub(super) fn slide_notes_image_size(
    width: u32,
    height: u32,
    viewport: iced::Size,
) -> Option<[u32; 2]> {
    let packed = UI.with_borrow_mut(|ui| {
        ui.slide_notes_image_size
            .call(
                &mut ui.store,
                (width, height, viewport.width, viewport.height),
            )
            .expect("size the slide notes preview in Wasm")
    });
    (packed != 0).then_some([packed as u32, (packed >> 32) as u32])
}

pub(super) fn slide_workspace_labels() -> &'static SlideWorkspaceLabels {
    static LABELS: OnceLock<SlideWorkspaceLabels> = OnceLock::new();
    LABELS.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [
                title,
                notes,
                read_only_notes,
                empty_notes,
                empty_slide,
                canvas,
                edit_text,
            ] = [0, 1, 2, 3, 4, 5, 6].map(|part| {
                let label = ui
                    .slide_workspace_label
                    .call(&mut ui.store, part)
                    .expect("read slide workspace label from Wasm");
                ui.text(label)
            });
            SlideWorkspaceLabels {
                title,
                notes,
                read_only_notes,
                empty_notes,
                empty_slide,
                canvas,
                edit_text,
            }
        })
    })
}

#[test]
fn wasm_slide_workspace_applies_editor_and_notes_pane_metrics() {
    use WorkspacePane::*;
    let slide = slide_workspace_layout(Slides, true, false);
    assert_eq!(
        (slide.title_size, slide.body_size, slide.spacing),
        (16, 20, 1)
    );
    assert_eq!(slide.title_padding, [4., 10.]);
    assert_eq!(slide.body_padding, [6., 10.]);
    assert!(slide.editable);
    assert!(!slide_workspace_layout(Slides, false, false).editable);
    assert!(!slide_workspace_layout(Slides, true, true).editable);
    let notes = slide_workspace_layout(SlideNotes, true, false);
    assert_eq!(
        (notes.title_size, notes.body_size, notes.spacing),
        (12, 16, 8)
    );
    assert_eq!(notes.title_padding, [6., 10.]);
    assert!(notes.editable);
    assert_eq!(slide_notes_portions(), (2, 1));
    assert_eq!(
        slide_notes_image_size(1120, 630, iced::Size::new(960., 150.)),
        Some([400, 225])
    );
    assert_eq!(
        slide_notes_image_size(1120, 630, iced::Size::new(960., 480.)),
        None
    );
    assert!(!slide_workspace_layout(ReadOnlySlideNotes, true, false).editable);
    assert!(!slide_workspace_layout(SlideNotes, true, true).editable);
    assert_eq!(
        slide_workspace_labels().empty_notes,
        "発表者ノートはありません"
    );
}

pub(super) struct RibbonTab {
    pub name: String,
    pub label: String,
    pub width: u8,
    pub height: u8,
    pub icon_size: u8,
    pub text_size: u8,
    pub padding: [u16; 2],
    pub underline: u8,
    #[cfg(test)]
    pub icon: Vec<[u8; 5]>,
}

pub(super) const RIBBON_TAB_COUNT: usize = 15;

pub(super) fn ribbon_tab_order(visible: u32) -> impl Iterator<Item = usize> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.tab_order
            .call(&mut ui.store, visible)
            .expect("read ribbon tab order in Wasm")
    });
    ordered_codes(plan).map(|code| (code - 1) as usize)
}

fn ribbon_tab_index(name: &str) -> Option<usize> {
    (0..RIBBON_TAB_COUNT).find(|&index| ribbon_tab(index).name == name)
}

pub(super) struct RibbonTabAppearance {
    pub(super) selected: u16,
    pub(super) tinted: u16,
    pub(super) surface: u16,
}

pub(super) fn ribbon_tab_appearance(name: &str, collapsed: bool) -> RibbonTabAppearance {
    let index = ribbon_tab_index(name).map_or(-1, |index| index as i32);
    let plan = UI.with_borrow_mut(|ui| {
        ui.tab_appearance
            .call(&mut ui.store, (index, collapsed.into()))
            .expect("read ribbon tab appearance in Wasm")
    });
    RibbonTabAppearance {
        selected: plan as u16,
        tinted: (plan >> 16) as u16,
        surface: (plan >> 32) as u16,
    }
}

pub(super) fn ribbon_active_tab(
    requested: &'static str,
    visible: u32,
    chart_sheet: bool,
) -> &'static str {
    let index = ribbon_tab_index(requested).map_or(-1, |index| index as i32);
    let active = UI.with_borrow_mut(|ui| {
        ui.active_tab
            .call(&mut ui.store, (index, visible, i32::from(chart_sheet)))
            .expect("select active ribbon tab in Wasm")
    });
    if active == index {
        requested
    } else {
        ribbon_tab(active as usize).name.as_str()
    }
}

#[derive(Clone, Copy)]
pub(super) struct RibbonStrip {
    pub single_row_max_height: f32,
    pub spacing: f32,
    pub height: u32,
}

pub(super) fn ribbon_strip() -> RibbonStrip {
    UI.with_borrow(|ui| ui.ribbon_strip)
}

pub(super) fn ribbon_tab_viewport(visible: u32, width: f32) -> Option<(u32, [u8; 3])> {
    let layout = UI.with_borrow_mut(|ui| {
        ui.tab_viewport
            .call(&mut ui.store, (visible, width))
            .expect("fit ribbon tabs in Wasm")
    });
    let [scrollbar_width, previous, list, next] = layout.to_le_bytes();
    (layout != 0).then_some((scrollbar_width.into(), [previous, list, next]))
}

pub(super) fn ribbon_tab_page(visible: u32, offset: f32, width: f32, content: f32, forward: bool) -> f32 {
    UI.with_borrow_mut(|ui| {
        ui.tab_page
            .call(&mut ui.store, (visible, offset, width, content, i32::from(forward)))
            .expect("page ribbon tabs in Wasm")
    })
}

pub(super) fn ribbon_command_page(offset: f32, width: f32, content: f32, direction: f32) -> f32 {
    UI.with_borrow_mut(|ui| {
        ui.command_page
            .call(&mut ui.store, (offset, width, content, direction))
            .expect("page ribbon commands in Wasm")
    })
}

pub(super) fn ribbon_wheel_scroll(
    offset: f32,
    width: f32,
    content: f32,
    delta: iced::mouse::ScrollDelta,
    vertical_overflow: f32,
) -> f32 {
    let (x, y, lines) = match delta {
        iced::mouse::ScrollDelta::Lines { x, y } => (x, y, 1),
        iced::mouse::ScrollDelta::Pixels { x, y } => (x, y, 0),
    };
    UI.with_borrow_mut(|ui| {
        ui.ribbon_wheel
            .call(
                &mut ui.store,
                (offset, width, content, x, y, lines, vertical_overflow),
            )
            .expect("scroll ribbon commands in Wasm")
    })
}

#[test]
fn bundled_ribbon_command_paging_keeps_overlap_and_clamps_edges() {
    assert_eq!(ribbon_command_page(0., 300., 900., 1.), 248.);
    assert_eq!(ribbon_command_page(580., 300., 900., 1.), 600.);
    assert_eq!(ribbon_command_page(10., 300., 900., -1.), 0.);
    assert_eq!(ribbon_command_page(0., 300., 200., 1.), 0.);
    assert_eq!(ribbon_command_page(10., 80., 900., 1.), 50.);
}

#[test]
fn bundled_ribbon_wheel_keeps_native_horizontal_and_vertical_gestures() {
    use iced::mouse::ScrollDelta::{Lines, Pixels};
    let scroll = |delta, overflow| ribbon_wheel_scroll(20., 300., 900., delta, overflow);
    assert_eq!(scroll(Lines { x: 0., y: -1. }, 0.), 80.);
    assert_eq!(scroll(Pixels { x: 0., y: -12.5 }, 0.), 32.5);
    assert_eq!(scroll(Pixels { x: 0., y: 60. }, 0.), 0.);
    assert_eq!(scroll(Lines { x: 1., y: -1. }, 0.), 20.);
    assert_eq!(scroll(Lines { x: 0., y: -1. }, 1.), 20.);
}

pub(super) fn ribbon_tab_reveal(visible: u32, name: &str, offset: f32, width: f32, content: f32) -> f32 {
    let index = ribbon_tab_index(name).map_or(u32::MAX, |index| index as u32);
    UI.with_borrow_mut(|ui| {
        ui.tab_reveal
            .call(&mut ui.store, (visible, index, offset, width, content))
            .expect("reveal ribbon tab in Wasm")
    })
}

pub(super) fn ribbon_tab(index: usize) -> &'static RibbonTab {
    static TABS: [OnceLock<RibbonTab>; RIBBON_TAB_COUNT] =
        [const { OnceLock::new() }; RIBBON_TAB_COUNT];
    TABS[index].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let mut read = |caption| {
                let value = ui
                    .tab_text
                    .call(&mut ui.store, (index as i32, caption))
                    .expect("read ribbon tab text in Wasm");
                ui.text(value)
            };
            let name = read(0);
            let label = read(1);
            let [width, height, icon_size, text_size, top, side, underline, _] = ui
                .tab_metrics
                .call(&mut ui.store, index as i32)
                .expect("read ribbon tab dimensions in Wasm")
                .to_le_bytes();
            #[cfg(test)]
            let icon = {
                let descriptor = ui
                    .tab_icon
                    .call(&mut ui.store, index as i32)
                    .expect("read ribbon tab icon in Wasm");
                let (icon, remainder) = ui.bytes(descriptor).as_chunks();
                assert!(
                    !icon.is_empty() && remainder.is_empty(),
                    "complete tab icon commands"
                );
                icon.to_vec()
            };
            RibbonTab {
                name,
                label,
                width,
                height,
                icon_size,
                text_size,
                padding: [top.into(), side.into()],
                underline,
                #[cfg(test)]
                icon,
            }
        })
    })
}

pub(super) fn ribbon_tab_raster(
    index: usize,
    accent: Option<Kind>,
) -> &'static iced::widget::image::Handle {
    static ICONS: [[OnceLock<iced::widget::image::Handle>; RIBBON_TAB_COUNT]; 4] =
        [const { [const { OnceLock::new() }; RIBBON_TAB_COUNT] }; 4];
    let tint = accent.map_or(-1, document_kind_code);
    ICONS[(tint + 1) as usize][index].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let descriptor = ui
                .tab_raster
                .call(&mut ui.store, (index as i32, tint))
                .expect("rasterize ribbon tab in Wasm");
            ui.icon_handle(descriptor)
        })
    })
}

pub(super) struct HeaderButton {
    pub label: String,
    pub tooltip: String,
    pub width: u8,
    pub height: u8,
    pub icon_size: u8,
    pub text_size: u8,
    pub padding: [u8; 2],
    #[cfg(test)]
    pub icon: Vec<[u8; 5]>,
    pub raster: iced::widget::image::Handle,
}

pub(super) struct RibbonButton {
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub icon_size: f32,
    pub text_size: f32,
    pub padding: [u16; 2],
    #[cfg(test)]
    pub icon: Vec<[u8; 5]>,
    pub raster: iced::widget::image::Handle,
}

pub(super) fn file_button(command: FileCommand) -> &'static RibbonButton {
    const COUNT: usize = FileCommand::NewMonthlySales as usize;
    static BUTTONS: [OnceLock<RibbonButton>; COUNT] = [const { OnceLock::new() }; COUNT];
    BUTTONS[command as usize - 1].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let text = ui
                .file_text
                .call(&mut ui.store, command as i32)
                .expect("read File ribbon caption in Wasm");
            let metrics = ui
                .file_metrics
                .call(&mut ui.store, command as i32)
                .expect("read File ribbon dimensions in Wasm");
            let descriptor = ui
                .file_icon
                .call(&mut ui.store, command as i32)
                .expect("read File ribbon icon in Wasm");
            ui.ribbon_button(text, metrics, descriptor)
        })
    })
}

pub(super) fn file_button_raster(command: FileCommand) -> &'static iced::widget::image::Handle {
    &file_button(command).raster
}

pub(super) struct PrintGroupStyle {
    pub label: String,
    pub separator: bool,
    pub header_format: bool,
}

pub(super) fn print_group(item: PrintGroup) -> &'static PrintGroupStyle {
    use crate::ui_abi::{PRINT_GROUP_HEADER_FORMAT, PRINT_GROUP_SEPARATOR};
    const COUNT: usize = PrintGroup::Output as usize + 1;
    static GROUPS: [OnceLock<PrintGroupStyle>; COUNT] = [const { OnceLock::new() }; COUNT];
    GROUPS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, flags] = [0, 1].map(|part| {
                ui.print_group
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read Print ribbon group from Wasm")
            });
            PrintGroupStyle {
                label: ui.text(label),
                separator: flags & PRINT_GROUP_SEPARATOR != 0,
                header_format: flags & PRINT_GROUP_HEADER_FORMAT != 0,
            }
        })
    })
}

pub(super) struct EmbeddedChartPrintRibbon {
    pub size_group: String,
    pub paper_group: String,
    pub preview: String,
    pub inherited_paper: String,
    pub custom_paper: String,
    pub details_group: String,
    pub apply_details: String,
    pub reset_page_setup: String,
    pub automatic: String,
    pub feed_group: String,
    pub tray_linked: String,
    pub link_tray: String,
    pub duplex_linked: String,
    pub link_duplex: String,
    pub reset_feed: String,
    pub detail_width: u32,
    pub detail_fields: [ChartPrintDetailField; 12],
}

pub(super) struct ChartPrintDetailField {
    pub index: usize,
    pub label: String,
    pub automatic: bool,
}

pub(super) fn embedded_chart_print_ribbon(
    tab: &str,
    selected: bool,
    chart_sheet: bool,
    read_only: bool,
) -> Option<(&'static EmbeddedChartPrintRibbon, bool)> {
    use crate::ui_abi::{
        EMBEDDED_CHART_PRINT_CHART_SHEET, EMBEDDED_CHART_PRINT_EDITABLE,
        EMBEDDED_CHART_PRINT_READ_ONLY, EMBEDDED_CHART_PRINT_SELECTED,
        EMBEDDED_CHART_PRINT_VISIBLE,
    };
    static RIBBON: OnceLock<EmbeddedChartPrintRibbon> = OnceLock::new();
    let tab = ribbon_tab_index(tab).map_or(-1, |index| index as i32);
    let context = u32::from(selected) * EMBEDDED_CHART_PRINT_SELECTED
        | u32::from(chart_sheet) * EMBEDDED_CHART_PRINT_CHART_SHEET
        | u32::from(read_only) * EMBEDDED_CHART_PRINT_READ_ONLY;
    UI.with_borrow_mut(|ui| {
        let plan = ui
            .embedded_chart_print_ribbon
            .call(&mut ui.store, (tab, context, 0))
            .expect("project embedded chart print controls in Wasm");
        if plan & EMBEDDED_CHART_PRINT_VISIBLE == 0 {
            return None;
        }
        let ribbon = RIBBON.get_or_init(|| {
            let spec = |ui: &mut UiRuntime, part| {
                ui.embedded_chart_print_ribbon
                    .call(&mut ui.store, (tab, context, part))
                    .expect("read embedded chart print ribbon definition in Wasm")
            };
            let label = |ui: &mut UiRuntime, part| {
                let value = spec(ui, part);
                ui.text(value)
            };
            let [
                size_group,
                paper_group,
                preview,
                inherited_paper,
                custom_paper,
                details_group,
                apply_details,
                reset_page_setup,
                automatic,
            ] = [1, 2, 3, 4, 5, 6, 7, 8, 9].map(|part| label(ui, part));
            let order = spec(ui, 10);
            let detail_fields = std::array::from_fn(|position| {
                let descriptor = (order >> (position * 5)) & 31;
                let index = (descriptor & 15) as usize;
                ChartPrintDetailField {
                    index,
                    label: label(ui, 16 + index as u32),
                    automatic: descriptor & 16 != 0,
                }
            });
            EmbeddedChartPrintRibbon {
                size_group,
                paper_group,
                preview,
                inherited_paper,
                custom_paper,
                details_group,
                apply_details,
                reset_page_setup,
                automatic,
                feed_group: label(ui, 12),
                tray_linked: label(ui, 13),
                link_tray: label(ui, 14),
                duplex_linked: label(ui, 15),
                link_duplex: label(ui, 28),
                reset_feed: label(ui, 29),
                detail_width: spec(ui, 11) as u32,
                detail_fields,
            }
        });
        Some((ribbon, plan & EMBEDDED_CHART_PRINT_EDITABLE != 0))
    })
}

#[test]
fn wasm_embedded_chart_print_ribbon_keeps_preview_available_in_read_only_documents() {
    for tab in ["グラフの書式", "図形の書式"] {
        assert!(embedded_chart_print_ribbon(tab, false, false, false).is_none());
        assert!(embedded_chart_print_ribbon(tab, true, true, false).is_none());
        for read_only in [false, true] {
            let (labels, editable) =
                embedded_chart_print_ribbon(tab, true, false, read_only).unwrap();
            assert_eq!(labels.size_group, "単独印刷のサイズ");
            assert_eq!(labels.paper_group, "単独印刷の用紙");
            assert_eq!(labels.feed_group, "単独印刷の給紙・両面");
            assert_eq!(labels.preview, "印刷確認");
            assert_eq!(labels.inherited_paper, "シートと同じ");
            assert_eq!(labels.custom_paper, "カスタム");
            assert_eq!(labels.details_group, "単独印刷の詳細（余白 pt）");
            assert_eq!(labels.reset_page_setup, "シート用紙設定に戻す");
            assert_eq!(labels.detail_width, 116);
            assert_eq!(
                labels.detail_fields.each_ref().map(|field| field.index),
                std::array::from_fn::<_, 12, _>(|index| index),
            );
            assert_eq!(
                labels.detail_fields.each_ref().map(|field| field.automatic),
                [
                    false, false, false, false, false, false, true, true, false, true, false, false
                ],
            );
            assert_eq!(labels.detail_fields[6].label, "横 DPI");
            assert_eq!(labels.detail_fields[11].label, "高さ mm");
            assert_eq!(editable, !read_only);
        }
    }
    for tab in ["グラフの系列", "ページ レイアウト", ""] {
        assert!(embedded_chart_print_ribbon(tab, true, false, false).is_none());
    }
}

pub(super) fn chart_print_size_controls(
    current: Option<PrintButton>,
    editable: bool,
) -> impl Iterator<Item = (PrintButton, bool, bool)> {
    use crate::ui_abi::CHART_PRINT_SIZE_SELECTED;
    let plan = UI.with_borrow_mut(|ui| {
        ui.chart_print_size_plan
            .call(
                &mut ui.store,
                (current.map_or(0, |item| item as u32 + 1), editable.into()),
            )
            .expect("project chart print size controls in Wasm")
    });
    plan.to_le_bytes()
        .into_iter()
        .take_while(|&code| code != 0)
        .map(|code| {
            let index = (code & !(RIBBON_CONTROL_ENABLED | CHART_PRINT_SIZE_SELECTED)) as usize - 1;
            (
                PrintButton::ALL[index],
                code & RIBBON_CONTROL_ENABLED != 0,
                code & CHART_PRINT_SIZE_SELECTED != 0,
            )
        })
}

pub(super) fn print_button_states(
    editable: bool,
    fit_pages: bool,
    scale: f32,
    append_range: bool,
    has_range: bool,
    (break_selections, has_breaks): ([Option<bool>; PrintButton::BREAK_SELECTIONS.len()], bool),
    unsupported_titles: bool,
) -> impl Fn(PrintButton) -> (bool, bool) {
    let flags = break_selections.into_iter().enumerate().fold(
        (u32::from(has_breaks) * PrintButton::HAS_BREAKS_FLAG)
            | (u32::from(unsupported_titles) * PrintButton::UNSUPPORTED_TITLES_FLAG),
        |packed, (i, selection)| {
            let state = selection.map_or(0, |selected| 1 + u32::from(selected));
            packed | (state << (i * 2))
        },
    );
    let states = UI.with_borrow_mut(|ui| {
        ui.print_button_states
            .call(
                &mut ui.store,
                (
                    editable.into(),
                    fit_pages.into(),
                    scale,
                    append_range.into(),
                    has_range.into(),
                    flags,
                ),
            )
            .expect("project print button states in Wasm")
    });
    move |item| {
        let bit = 1 << item as u32;
        (states & bit != 0, (states >> 32) & bit != 0)
    }
}

pub(super) fn print_button(item: PrintButton) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; PrintButton::ALL.len()] =
        [const { OnceLock::new() }; PrintButton::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.print_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read Print ribbon button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

pub(super) fn view_button(item: ViewButton) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; ViewButton::ALL.len()] =
        [const { OnceLock::new() }; ViewButton::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.view_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read View ribbon button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

pub(super) fn dimension_groups() -> &'static [[DimensionCommand; 2]; 8] {
    static GROUPS: OnceLock<[[DimensionCommand; 2]; 8]> = OnceLock::new();
    GROUPS.get_or_init(|| {
        let packed = UI.with_borrow_mut(|ui| {
            ui.dimension_groups
                .call(&mut ui.store, ())
                .expect("build row and column ribbon in Wasm")
        });
        std::array::from_fn(|group| {
            std::array::from_fn(|slot| {
                let code = ((packed >> (group * 8 + slot * 4)) & 15) as usize;
                DimensionCommand::ALL[code]
            })
        })
    })
}

pub(super) fn dimension_enabled(editable: bool, rows: [u8; 3], columns: [u8; 3]) -> u32 {
    let encode = |[max, depth, adjacent]: [u8; 3]| u32::from_le_bytes([max, depth, adjacent, 0]);
    UI.with_borrow_mut(|ui| {
        ui.dimension_enabled
            .call(
                &mut ui.store,
                (editable.into(), encode(rows), encode(columns)),
            )
            .expect("evaluate row and column ribbon commands in Wasm")
    })
}

pub(super) fn dimension_button(item: DimensionCommand) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; DimensionCommand::ALL.len()] =
        [const { OnceLock::new() }; DimensionCommand::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.dimension_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read row and column ribbon button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

pub(super) fn clipboard_commands(
    kind: Kind,
    read_only: bool,
    cut_available: bool,
    copied_cells: bool,
) -> impl Iterator<Item = (ClipboardButton, bool)> {
    use crate::ui_abi::{CLIPBOARD_CAN_CUT, CLIPBOARD_COPIED_CELLS, CLIPBOARD_READ_ONLY, CLIPBOARD_SHEET};
    let flags = (u32::from(read_only) * CLIPBOARD_READ_ONLY)
        | (u32::from(cut_available) * CLIPBOARD_CAN_CUT)
        | (u32::from(kind == Kind::Spreadsheet) * CLIPBOARD_SHEET)
        | (u32::from(copied_cells) * CLIPBOARD_COPIED_CELLS);
    let plan = UI.with_borrow_mut(|ui| {
        ui.clipboard_commands
            .call(&mut ui.store, flags)
            .expect("build Clipboard ribbon in Wasm")
    });
    ribbon_control_states(plan.to_le_bytes(), &ClipboardButton::ALL)
}

pub(super) fn clipboard_button(item: ClipboardButton) -> &'static (RibbonButton, String) {
    static BUTTONS: [OnceLock<(RibbonButton, String)>; ClipboardButton::ALL.len()] =
        [const { OnceLock::new() }; ClipboardButton::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon, help] = [0, 1, 2, 3].map(|part| {
                ui.clipboard_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read Clipboard ribbon button from Wasm")
            });
            (ui.ribbon_button(label, metrics, icon), ui.text(help))
        })
    })
}

pub(super) fn slide_structure_commands(
    index: usize,
    count: usize,
    read_only: bool,
    hidden: bool,
) -> impl Iterator<Item = (ItemStructureButton, bool)> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.slide_structure_commands
            .call(
                &mut ui.store,
                (
                    u32::try_from(index).unwrap_or(u32::MAX),
                    u32::try_from(count).unwrap_or(u32::MAX),
                    u32::from(read_only) | (u32::from(hidden) << 1),
                ),
            )
            .expect("build slide structure ribbon in Wasm")
    });
    ribbon_control_states(plan.to_le_bytes(), &ItemStructureButton::ALL)
}

pub(super) fn slide_structure_button(item: ItemStructureButton) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; ItemStructureButton::ALL.len()] =
        [const { OnceLock::new() }; ItemStructureButton::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.slide_structure_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read slide structure ribbon button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

pub(super) fn sheet_structure_commands(
    read_only: bool,
    other_visible: bool,
) -> impl Iterator<Item = (ItemStructureButton, bool)> {
    let flags = u32::from(read_only) | (u32::from(other_visible) << 1);
    let plan = UI.with_borrow_mut(|ui| {
        ui.sheet_structure_commands
            .call(&mut ui.store, flags)
            .expect("build sheet structure ribbon in Wasm")
    });
    ribbon_control_states(plan.to_le_bytes(), &ItemStructureButton::ALL)
}

pub(super) struct SheetTabMenu {
    pub enabled: u8,
    pub height: f32,
    pub text_size: u32,
    pub control_padding: [u16; 2],
    pub panel_padding: u16,
    pub width: f32,
    pub rows: [u8; 4],
}

pub(super) fn sheet_tab_menu(available: u8) -> SheetTabMenu {
    let (metrics, rows) = UI.with_borrow_mut(|ui| {
        let metrics = ui
            .sheet_tab_menu
            .call(&mut ui.store, available.into())
            .expect("lay out sheet tab menu in Wasm");
        let rows = ui
            .sheet_tab_menu_rows
            .call(&mut ui.store, u32::from(metrics as u8))
            .expect("order sheet tab menu rows in Wasm");
        (metrics, rows)
    });
    let [
        enabled,
        height,
        text,
        top,
        side,
        padding,
        width_low,
        width_high,
    ] = metrics.to_le_bytes();
    SheetTabMenu {
        enabled,
        height: height.into(),
        text_size: text.into(),
        control_padding: [top.into(), side.into()],
        panel_padding: padding.into(),
        width: u16::from_le_bytes([width_low, width_high]).into(),
        rows: rows.to_le_bytes(),
    }
}

pub(super) fn sheet_tab_drop_target(
    source: usize,
    target: usize,
    bounds: iced::Rectangle,
    origin: iced::Point,
    point: iced::Point,
    copy: bool,
) -> Option<(f32, f32)> {
    if !bounds.contains(point) {
        return None;
    }
    let marker = UI.with_borrow_mut(|ui| {
        ui.sheet_tab_drop_target
            .call(&mut ui.store, (
                source as u32, target as u32, bounds.width, point.x - origin.x, point.y - origin.y,
                if copy { point.x - bounds.x } else { -1. },
            ))
            .expect("resolve sheet tab drop target in Wasm")
    });
    (marker != 0).then_some((
        f32::from_bits(marker as u32),
        f32::from_bits((marker >> 32) as u32),
    ))
}

pub(super) fn sheet_tab_drag_started(origin: iced::Point, point: iced::Point) -> bool {
    UI.with_borrow_mut(|ui| {
        ui.sheet_tab_drag_started
            .call(&mut ui.store, (point.x - origin.x, point.y - origin.y))
            .expect("classify sheet tab movement in Wasm")
            != 0
    })
}

pub(super) fn sheet_tab_edge_scroll(offset: f32, width: f32, content: f32, x: f32) -> f32 {
    UI.with_borrow_mut(|ui| {
        ui.sheet_tab_edge_scroll
            .call(&mut ui.store, (offset, width, content, x))
            .expect("scroll sheet tabs at the viewport edge in Wasm")
    })
}

#[test]
fn bundled_guest_scrolls_sheet_tab_edges_and_stops_at_content_limits() {
    assert_eq!(sheet_tab_edge_scroll(40., 200., 500., 1.), 24.);
    assert_eq!(sheet_tab_edge_scroll(40., 200., 500., 198.), 56.);
    assert_eq!(sheet_tab_edge_scroll(40., 200., 500., 100.), 40.);
    assert_eq!(sheet_tab_edge_scroll(40., 200., 500., 200.), 40.);
    assert_eq!(sheet_tab_edge_scroll(5., 200., 500., 1.), 0.);
    assert_eq!(sheet_tab_edge_scroll(295., 200., 500., 198.), 300.);
}

pub(super) fn sheet_tab_menu_open(selected: bool, spreadsheet: bool, read_only: bool) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.sheet_tab_menu_open
            .call(
                &mut ui.store,
                (selected.into(), spreadsheet.into(), read_only.into()),
            )
            .expect("open sheet tab menu in Wasm")
    })
}

pub(super) fn sheet_tab_menu_bounds(
    viewport: iced::Size,
    desired: iced::Size,
    status_height: u32,
) -> iced::Rectangle {
    UI.with_borrow_mut(|ui| {
        let mut axis = |viewport, desired, vertical| {
            let value = ui
                .sheet_tab_menu_axis
                .call(
                    &mut ui.store,
                    (viewport, desired, status_height as f32, vertical),
                )
                .expect("position sheet tab menu in Wasm");
            (
                f32::from_bits(value as u32),
                f32::from_bits((value >> 32) as u32),
            )
        };
        let (x, width) = axis(viewport.width, desired.width, 0);
        let (y, height) = axis(viewport.height, desired.height, 1);
        iced::Rectangle {
            x,
            y,
            width,
            height,
        }
    })
}

pub(super) struct SheetTabStyle {
    pub text_size: u32,
    pub padding: [f32; 2],
    pub underline: u32,
    pub name_limit: usize,
    pub active_color: [u8; 3],
}

pub(super) fn sheet_tab_style(active: bool, colored: bool) -> SheetTabStyle {
    let flags = u32::from(active) | (u32::from(colored) << 1);
    let [size, vertical, horizontal, underline, limit, r, g, b] = UI.with_borrow_mut(|ui| {
        ui.sheet_tab_style
            .call(&mut ui.store, flags)
            .expect("read sheet tab style from Wasm")
            .to_le_bytes()
    });
    SheetTabStyle {
        text_size: size.into(),
        padding: [vertical.into(), horizontal.into()],
        underline: underline.into(),
        name_limit: limit.into(),
        active_color: [r, g, b],
    }
}

pub(super) fn sheet_structure_button(item: ItemStructureButton) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; ItemStructureButton::ALL.len()] = [const { OnceLock::new() }; ItemStructureButton::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.sheet_structure_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read sheet structure ribbon button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

#[test]
fn wasm_sheet_commands_keep_a_visible_sheet_and_respect_read_only() {
    use ItemStructureButton::{Add, Duplicate, Remove};
    let commands = |read_only, other_visible| {
        sheet_structure_commands(read_only, other_visible).collect::<Vec<_>>()
    };
    assert_eq!(commands(false, false), [(Add, true), (Remove, false), (Duplicate, true)]);
    assert_eq!(commands(false, true), [(Add, true), (Remove, true), (Duplicate, true)]);
    assert_eq!(commands(true, true), [(Add, false), (Remove, false), (Duplicate, false)]);
    assert_eq!(sheet_structure_button(Add).label, "新規シート");
    assert_eq!(sheet_structure_button(Remove).label, "削除");
    assert_eq!(sheet_structure_button(Duplicate).label, "複製");
    assert_eq!(sheet_tab_style(false, false).underline, 0);
    assert_eq!(sheet_tab_style(false, true).underline, 1);
    assert_eq!(sheet_tab_style(true, true).underline, 2);
    assert_eq!(sheet_tab_style(true, false).name_limit, 12);
}

pub(super) fn slide_option(
    index: usize,
    slide: &crate::model::Slide,
) -> super::slide_picker::PickerOption {
    let title = slide.title.trim();
    let label = UI.with_borrow_mut(|ui| {
        let flags = u32::from(slide.hidden) | (u32::from(title.is_empty()) << 1);
        let prefix = ui
            .slide_option_prefix
            .call(&mut ui.store, (index as u64, flags))
            .expect("format slide picker item in Wasm");
        let mut label = ui.text(prefix);
        label.push_str(title);
        label
    });
    super::slide_picker::PickerOption { index, label }
}

pub(super) struct SlidePicker {
    pub placeholder: String,
    pub width: u32,
    pub text_size: u32,
    pub padding: [u16; 2],
    pub menu_width: f32,
}

pub(super) fn slide_picker() -> &'static SlidePicker {
    static PICKER: OnceLock<SlidePicker> = OnceLock::new();
    PICKER.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [placeholder, metrics] = [0, 1].map(|part| {
                ui.slide_picker
                    .call(&mut ui.store, part)
                    .expect("read slide picker metrics from Wasm")
            });
            let [
                width,
                text_size,
                vertical,
                horizontal,
                menu_low,
                menu_high,
                ..,
            ] = metrics.to_le_bytes();
            SlidePicker {
                placeholder: ui.text(placeholder),
                width: width.into(),
                text_size: text_size.into(),
                padding: [vertical.into(), horizontal.into()],
                menu_width: u16::from_le_bytes([menu_low, menu_high]).into(),
            }
        })
    })
}

pub(super) fn slide_picker_select(index: usize, count: usize) -> Option<usize> {
    UI.with_borrow_mut(|ui| {
        ui.slide_picker_select
            .call(&mut ui.store, (index as u64, count as u64))
            .expect("select slide picker item in Wasm")
            .checked_sub(1)
            .map(|index| index as usize)
    })
}

pub(super) struct SlideHandoutControls {
    buttons: [u8; SlideHandoutButton::ALL.len()],
    selected: u8,
    pub layout_width: u32,
    pub text_size: u32,
    pub padding: [u16; 2],
    pub spacing: u32,
}

impl SlideHandoutControls {
    pub(super) fn buttons(&self) -> impl Iterator<Item = (SlideHandoutButton, bool, bool)> + use<> {
        let selected = self.selected;
        ribbon_control_states(self.buttons, &SlideHandoutButton::ALL)
            .map(move |(item, enabled)| (item, enabled, selected & (1 << item as u8) != 0))
    }
}

pub(super) fn slide_handout_controls(
    read_only: bool,
    layout: Handout,
    frame: bool,
    hidden: bool,
    fit: bool,
    vertical: bool,
    right_to_left: bool,
) -> SlideHandoutControls {
    let flags = [
        read_only,
        layout == Handout::Single,
        frame,
        hidden,
        fit,
        vertical,
        layout.supports_order(),
        right_to_left,
    ]
    .into_iter()
    .enumerate()
    .fold(0, |flags, (bit, set)| flags | (u32::from(set) << bit));
    let [frame, hidden, fit, vertical, direction, state, width, size] = UI.with_borrow_mut(|ui| {
        ui.slide_handout_commands
            .call(&mut ui.store, flags)
            .expect("read slide handout ribbon from Wasm")
            .to_le_bytes()
    });
    SlideHandoutControls {
        buttons: [frame, hidden, fit, vertical, direction],
        selected: state & 31,
        layout_width: width.into(),
        text_size: size.into(),
        padding: crate::ui_abi::RIBBON_FIELD_PADDING.map(u16::from),
        spacing: (state >> 5).into(),
    }
}

pub(super) fn slide_handout_button(item: SlideHandoutButton) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; SlideHandoutButton::ALL.len()] =
        [const { OnceLock::new() }; SlideHandoutButton::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.slide_handout_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read slide handout ribbon button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct RibbonChoice<T> {
    pub value: T,
    label: String,
}

impl<T> std::fmt::Display for RibbonChoice<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

pub(super) fn pivot_display_options() -> &'static [RibbonChoice<DisplayMode>] {
    use DisplayMode::*;
    static OPTIONS: OnceLock<Vec<RibbonChoice<DisplayMode>>> = OnceLock::new();
    OPTIONS.get_or_init(|| {
        pivot_value_options(false, &[Normal, GrandPercent, ColumnPercent, RowPercent, Index])
    })
}

pub(super) fn pivot_aggregate_options() -> &'static [RibbonChoice<Aggregate>] {
    static OPTIONS: OnceLock<Vec<RibbonChoice<Aggregate>>> = OnceLock::new();
    OPTIONS.get_or_init(|| pivot_value_options(true, &Aggregate::UI_CODES))
}

fn pivot_value_options<T: Copy>(aggregate: bool, codes: &[T]) -> Vec<RibbonChoice<T>> {
    let category = u32::from(aggregate);
    UI.with_borrow_mut(|ui| {
        (0..)
            .map_while(|slot| {
                let id = ui
                    .pivot_value_option
                    .call(&mut ui.store, (category, slot, 0))
                    .expect("read pivot choice from Wasm");
                let index = id.checked_sub(1)? as usize;
                let label = ui
                    .pivot_value_option
                    .call(&mut ui.store, (category, slot, 1))
                    .expect("read pivot choice label from Wasm");
                Some(RibbonChoice {
                    value: codes[index],
                    label: ui.text(label),
                })
            })
            .collect()
    })
}

#[test]
fn pivot_display_choices_follow_the_wasm_labels_and_order() {
    use crate::formats::pivot_cache::DisplayMode::*;
    let actual: Vec<_> = pivot_display_options()
        .iter()
        .map(|choice| (choice.value, choice.label.as_str()))
        .collect();
    assert_eq!(
        actual,
        [
            (Normal, "通常"),
            (GrandPercent, "総計に対する比率"),
            (ColumnPercent, "列集計に対する比率"),
            (RowPercent, "行集計に対する比率"),
            (Index, "指数"),
        ]
    );
}

#[test]
fn pivot_aggregate_choices_match_the_workbook_calculations() {
    let choices = pivot_aggregate_options();
    assert_eq!(choices.len(), Aggregate::UI_CODES.len());
    for (choice, aggregate) in choices.iter().zip(Aggregate::UI_CODES) {
        assert_eq!(choice.value, aggregate);
        assert_eq!(choice.label, aggregate.to_string());
    }
}

pub(super) fn slide_handout_layouts() -> &'static [RibbonChoice<Handout>] {
    static OPTIONS: OnceLock<Vec<RibbonChoice<Handout>>> = OnceLock::new();
    OPTIONS.get_or_init(|| slide_handout_options(false, &Handout::ALL))
}

pub(super) fn slide_handout_colors() -> &'static [RibbonChoice<SlidePrintColor>] {
    static OPTIONS: OnceLock<Vec<RibbonChoice<SlidePrintColor>>> = OnceLock::new();
    OPTIONS.get_or_init(|| {
        use SlidePrintColor::*;
        slide_handout_options(true, &[Color, Grayscale, BlackWhite])
    })
}

fn slide_handout_options<T: Copy>(colors: bool, values: &[T]) -> Vec<RibbonChoice<T>> {
    UI.with_borrow_mut(|ui| {
        let kind = u32::from(colors);
        let options = ui
            .slide_handout_options
            .call(&mut ui.store, kind)
            .expect("read slide handout options in Wasm");
        (0..16)
            .map(|slot| ((options >> (slot * 4)) & 15) as u8)
            .take_while(|code| *code != 0)
            .map(|code| {
                let index = u32::from(code - 1);
                let label = ui
                    .slide_handout_option_label
                    .call(&mut ui.store, (kind, index))
                    .expect("read slide handout option label in Wasm");
                RibbonChoice {
                    value: values[index as usize],
                    label: ui.text(label),
                }
            })
            .collect()
    })
}

#[test]
fn wasm_handout_ribbon_disables_fit_outside_single_slide_output() {
    use SlideHandoutButton::*;
    let controls = slide_handout_controls(false, Handout::Single, true, false, true, true, false);
    assert_eq!(
        controls.buttons().collect::<Vec<_>>(),
        [
            (Frame, true, true),
            (Hidden, true, false),
            (Fit, true, true),
            (Vertical, false, false),
            (RightToLeft, true, false),
        ]
    );
    let controls = slide_handout_controls(false, Handout::Six, true, true, true, true, true);
    assert_eq!(
        controls.buttons().collect::<Vec<_>>(),
        [
            (Frame, true, true),
            (Hidden, true, true),
            (Fit, false, false),
            (Vertical, true, true),
            (RightToLeft, true, true),
        ]
    );
    let controls = slide_handout_controls(true, Handout::Six, false, true, true, true, true);
    assert!(controls.buttons().all(|(_, enabled, _)| !enabled));
    assert_eq!(slide_handout_button(Fit).label, "用紙に合わせる");
    assert_eq!(slide_handout_button(RightToLeft).label, "右から左");
    let layouts = slide_handout_layouts();
    assert_eq!(
        layouts
            .iter()
            .map(|option| option.value)
            .collect::<Vec<_>>(),
        Handout::ALL
    );
    assert_eq!(layouts[0].to_string(), "フルページのスライド");
    assert_eq!(layouts[2].to_string(), "3スライド＋メモ欄");
    assert_eq!(layouts[6].to_string(), "ノートページ");
    assert_eq!(layouts[7].to_string(), "配布資料（1スライド）");
    assert_eq!(layouts[8].to_string(), "アウトライン");
    let colors = slide_handout_colors();
    assert_eq!(
        colors.iter().map(|option| option.value).collect::<Vec<_>>(),
        [
            SlidePrintColor::Color,
            SlidePrintColor::Grayscale,
            SlidePrintColor::BlackWhite,
        ]
    );
    assert_eq!(colors[1].to_string(), "グレー印刷");
}

#[test]
fn wasm_slide_picker_keeps_multilingual_titles_and_validates_indices() {
    let mut document = crate::model::Document::new(Kind::Presentation);
    let crate::model::Content::Slides(slides) = &mut document.content else {
        unreachable!();
    };
    let slide = &mut slides[0];
    slide.title = " 企画 / 中文 / 한국어 / Tiếng Việt 🧑‍💻 ".into();
    slide.hidden = true;
    assert_eq!(
        slide_option(11, slide).to_string(),
        "12 〔非表示〕企画 / 中文 / 한국어 / Tiếng Việt 🧑‍💻"
    );
    slide.title = "　".into();
    assert_eq!(slide_option(1, slide).to_string(), "2 〔非表示〕無題");
    let picker = slide_picker();
    assert_eq!(picker.placeholder, "スライド");
    assert_eq!(
        (picker.width, picker.text_size, picker.padding),
        (140, 14, [5, 8])
    );
    assert!(picker.menu_width > picker.width as f32);
    assert_eq!(slide_picker_select(0, 2), Some(0));
    assert_eq!(slide_picker_select(1, 2), Some(1));
    assert_eq!(slide_picker_select(2, 2), None);
    assert_eq!(slide_picker_select(0, 0), None);
}

#[test]
fn wasm_slide_structure_buttons_follow_selection_and_read_only_state() {
    use ItemStructureButton::*;
    let plan = |index, count, read_only, hidden| {
        slide_structure_commands(index, count, read_only, hidden).collect::<Vec<_>>()
    };
    assert_eq!(
        plan(0, 1, false, false),
        [
            (Add, true),
            (Remove, false),
            (MoveEarlier, false),
            (MoveLater, false),
            (Hide, true),
            (Duplicate, true),
        ]
    );
    assert_eq!(
        plan(0, 2, false, false)[2..4],
        [(MoveEarlier, false), (MoveLater, true)]
    );
    assert_eq!(
        plan(1, 2, false, true)[1..],
        [
            (Remove, true),
            (MoveEarlier, true),
            (MoveLater, false),
            (Show, true),
            (Duplicate, true),
        ]
    );
    assert!(plan(1, 2, true, true).iter().all(|(_, enabled)| !enabled));
    assert!(
        plan(0, 0, false, false)[1..]
            .iter()
            .all(|(_, enabled)| !enabled)
    );
    assert_eq!(slide_structure_button(Show).label, "再表示");
    assert_eq!(slide_structure_button(Hide).label, "非表示");
}

pub(super) fn data_group_plan(available: u32) -> impl Iterator<Item = (DataGroup, bool)> {
    let pages = UI.with_borrow_mut(|ui| {
        [0, 1].map(|page| {
            ui.data_group_plan
                .call(&mut ui.store, (available, page))
                .expect("build Data ribbon group plan in Wasm")
                .to_le_bytes()
        })
    });
    pages
        .into_iter()
        .flatten()
        .take_while(|&code| code != 0)
        .map(|code| {
            let group = DataGroup::ALL[usize::from(code & !DATA_GROUP_SEPARATOR) - 1];
            (group, code & DATA_GROUP_SEPARATOR != 0)
        })
}

pub(super) fn data_group_metrics() -> [u32; 4] {
    UI.with_borrow(|ui| ui.data_group_metrics)
}

pub(super) fn data_group_label(group: DataGroup) -> &'static str {
    static LABELS: [OnceLock<String>; DataGroup::ALL.len()] =
        [const { OnceLock::new() }; DataGroup::ALL.len()];
    LABELS[group as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let label = ui
                .data_group_label
                .call(&mut ui.store, group as u32)
                .expect("read Data ribbon group label from Wasm");
            ui.text(label)
        })
    })
}

pub(super) fn data_controls(
    read_only: bool,
    active: impl Into<u8>,
    section: DataSection,
) -> impl Iterator<Item = (DataControl, bool)> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.data_controls
            .call(
                &mut ui.store,
                (read_only.into(), i32::from(active.into()), section as i32),
            )
            .expect("build Data ribbon in Wasm")
    });
    ribbon_control_states(plan.to_le_bytes(), &DataControl::ALL)
}

pub(super) fn data_button(item: DataControl) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; DataControl::ALL.len()] =
        [const { OnceLock::new() }; DataControl::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.data_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read Data ribbon button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

pub(super) fn pivot_print_button_state(editable: bool, current: Option<bool>) -> (bool, bool) {
    UI.with_borrow_mut(|ui| {
        let state = ui
            .pivot_print_button_state
            .call(
                &mut ui.store,
                (editable.into(), current.map_or(-1, i32::from)),
            )
            .expect("read pivot print button state from Wasm");
        (state & 1 != 0, state & 2 != 0)
    })
}

#[test]
fn bundled_guest_controls_pivot_print_toggle_availability_and_highlighting() {
    for (editable, current, expected) in [
        (true, None, (false, false)),
        (true, Some(false), (true, false)),
        (true, Some(true), (true, true)),
        (false, None, (false, false)),
        (false, Some(false), (false, false)),
        (false, Some(true), (false, true)),
    ] {
        assert_eq!(pivot_print_button_state(editable, current), expected);
    }
}

pub(super) struct DataField {
    pub label: String,
    pub width: u32,
    pub height: u16,
    pub label_size: f32,
    pub text_size: f32,
    pub padding: u16,
}

pub(super) fn data_field(item: DataControl) -> &'static DataField {
    static FIELDS: [OnceLock<DataField>; DataControl::ALL.len()] =
        [const { OnceLock::new() }; DataControl::ALL.len()];
    FIELDS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics] = [0, 1].map(|part| {
                ui.data_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read Data ribbon field from Wasm")
            });
            let [width, height, _, text_size, padding, label_size, _, _] = metrics.to_le_bytes();
            DataField {
                label: ui.text(label),
                width: width.into(),
                height: height.into(),
                label_size: label_size.into(),
                text_size: text_size.into(),
                padding: padding.into(),
            }
        })
    })
}

fn ribbon_control_states<T: Copy>(
    codes: impl IntoIterator<Item = u8>,
    items: &[T],
) -> impl Iterator<Item = (T, bool)> {
    codes
        .into_iter()
        .take_while(|code| *code != 0)
        .map(move |code| {
            let item = items[usize::from(code & !RIBBON_CONTROL_ENABLED) - 1];
            (item, code & RIBBON_CONTROL_ENABLED != 0)
        })
}

pub(super) fn search_controls(
    kind: Kind,
    has_query: bool,
    read_only: bool,
) -> impl Iterator<Item = (SearchControl, bool)> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.search
            .call(
                &mut ui.store,
                (document_kind_code(kind), has_query.into(), read_only.into()),
            )
            .expect("build Search ribbon in Wasm")
    });
    SearchControl::ALL.into_iter().filter_map(move |item| {
        let state = (plan >> (item as u32 * 2)) & 3;
        (state != 0).then_some((item, state == 2))
    })
}

pub(super) fn search_button(item: SearchControl) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; SearchControl::ALL.len()] =
        [const { OnceLock::new() }; SearchControl::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.search_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read Search ribbon button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

pub(super) struct RibbonInput {
    pub label: String,
    pub hint: String,
    pub width: u32,
    pub height: f32,
    pub text_size: f32,
    pub padding: [u16; 2],
}

fn ribbon_input(ui: &UiRuntime, label: u64, metrics: u64, hint: u64) -> RibbonInput {
    let [width, height, _, text_size, top, side, _, _] = metrics.to_le_bytes();
    RibbonInput {
        label: ui.text(label),
        hint: ui.text(hint),
        width: width.into(),
        height: height.into(),
        text_size: text_size.into(),
        padding: [top.into(), side.into()],
    }
}

pub(super) fn file_print_label(item: crate::ui_abi::FilePrintLabel) -> &'static str {
    const COUNT: usize = crate::ui_abi::FilePrintLabel::CustomTray as usize + 1;
    static LABELS: [OnceLock<String>; COUNT] = [const { OnceLock::new() }; COUNT];
    LABELS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let label = ui
                .file_print_label
                .call(&mut ui.store, item as u32)
                .expect("read file print label from Wasm");
            ui.text(label)
        })
    })
}

pub(super) fn print_field(item: PrintField) -> &'static RibbonInput {
    static FIELDS: [OnceLock<RibbonInput>; PrintField::ALL.len()] =
        [const { OnceLock::new() }; PrintField::ALL.len()];
    FIELDS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, hint] = [0, 1, 3].map(|part| {
                ui.print_field
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read Page Layout ribbon field from Wasm")
            });
            ribbon_input(ui, label, metrics, hint)
        })
    })
}

pub(super) fn print_feed_options(item: PrintField) -> &'static [(u16, String)] {
    type Choices = Vec<(u16, String)>;
    static TRAYS: OnceLock<Choices> = OnceLock::new();
    static DUPLEX: OnceLock<Choices> = OnceLock::new();
    let choices = match item {
        PrintField::PaperSource => &TRAYS,
        PrintField::Duplex => &DUPLEX,
        _ => unreachable!("print feed field"),
    };
    choices.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            (4..)
                .step_by(2)
                .map_while(|part| {
                    let mut read = |part| {
                        ui.print_field
                            .call(&mut ui.store, (item as u32, part))
                            .expect("read print feed choice in Wasm")
                    };
                    let code = read(part).checked_sub(1)?;
                    let label = read(part + 1);
                    Some((u16::try_from(code).expect("print feed code"), ui.text(label)))
                })
                .collect()
        })
    })
}

type PrintItemOptions = (RibbonInput, Vec<(crate::ui_abi::PrintItemChoice, String)>);

pub(super) fn print_item(item: crate::ui_abi::PrintItem) -> &'static PrintItemOptions {
    static ITEMS: [OnceLock<PrintItemOptions>; 2] = [const { OnceLock::new() }; 2];
    ITEMS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let mut part = |part| {
                ui.print_item
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read print options from Wasm")
            };
            let label = part(0);
            let metrics = part(1);
            let choices: Vec<_> = (2..)
                .step_by(2)
                .map_while(|index| {
                    let code = part(index);
                    (code != 0).then(|| {
                        (crate::ui_abi::PrintItemChoice::from_code(code), part(index + 1))
                    })
                })
                .collect();
            (
                ribbon_input(ui, label, metrics, 0),
                choices
                    .into_iter()
                    .map(|(choice, label)| (choice, ui.text(label)))
                    .collect(),
            )
        })
    })
}

pub(super) struct PrintToggleStyle {
    pub label: String,
    pub size: f32,
    pub text_size: f32,
}

pub(super) fn print_toggle(item: PrintToggle) -> &'static PrintToggleStyle {
    static TOGGLES: [OnceLock<PrintToggleStyle>; PrintToggle::ALL.len()] =
        [const { OnceLock::new() }; PrintToggle::ALL.len()];
    TOGGLES[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics] = [0, 1].map(|part| {
                ui.print_toggle
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read print checkbox from Wasm")
            });
            let [size, text_size, ..] = metrics.to_le_bytes();
            PrintToggleStyle {
                label: ui.text(label),
                size: size.into(),
                text_size: text_size.into(),
            }
        })
    })
}

pub(super) struct PrintTargetControls {
    pub options: Vec<PrintTarget>,
    pub sheet_menu: bool,
    pub ignore_area: bool,
    pub current: PrintTarget,
}

fn print_target_mask(chart_sheet: bool, chart_available: bool, current: PrintTarget) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.print_target_options
            .call(
                &mut ui.store,
                (chart_sheet.into(), chart_available.into(), current as u32),
            )
            .expect("read print scope options from Wasm")
    })
}

pub(super) fn effective_print_target(chart_sheet: bool, current: PrintTarget) -> PrintTarget {
    if !chart_sheet {
        return current;
    }
    decode_print_target(print_target_mask(true, false, current))
}

fn decode_print_target(mask: u32) -> PrintTarget {
    PrintTarget::ALL[(mask >> crate::ui_abi::PRINT_TARGET_CURRENT_SHIFT) as usize]
}

pub(super) fn print_target_controls(
    chart_sheet: bool,
    chart_available: bool,
    current: PrintTarget,
) -> PrintTargetControls {
    let mask = print_target_mask(chart_sheet, chart_available, current);
    let options = PrintTarget::ALL
        .into_iter()
        .filter(|item| mask & (1 << *item as u8) != 0)
        .collect();
    PrintTargetControls {
        options,
        current: decode_print_target(mask),
        sheet_menu: mask & crate::ui_abi::PRINT_TARGET_SHEET_MENU != 0,
        ignore_area: mask & crate::ui_abi::PRINT_TARGET_IGNORE_AREA != 0,
    }
}

pub(super) fn print_target_label(item: PrintTarget) -> &'static str {
    static LABELS: [OnceLock<String>; PrintTarget::ALL.len()] =
        [const { OnceLock::new() }; PrintTarget::ALL.len()];
    LABELS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let descriptor = ui
                .print_target_label
                .call(&mut ui.store, item as u32)
                .expect("read print scope label from Wasm");
            ui.text(descriptor)
        })
    })
}

pub(super) fn slide_print_target_options(saved_show: bool) -> Vec<SlidePrintTarget> {
    let mask = UI.with_borrow_mut(|ui| {
        ui.slide_print_target_options
            .call(&mut ui.store, saved_show.into())
            .expect("read slide print scope options from Wasm")
    });
    SlidePrintTarget::ALL
        .into_iter()
        .filter(|item| mask & (1 << *item as u8) != 0)
        .collect()
}

pub(super) fn slide_print_target_label(item: SlidePrintTarget) -> &'static str {
    static LABELS: [OnceLock<String>; SlidePrintTarget::ALL.len()] =
        [const { OnceLock::new() }; SlidePrintTarget::ALL.len()];
    LABELS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let descriptor = ui
                .slide_print_target_label
                .call(&mut ui.store, item as u32)
                .expect("read slide print scope label from Wasm");
            ui.text(descriptor)
        })
    })
}

pub(super) fn search_field(item: SearchControl) -> &'static RibbonInput {
    static FIELDS: [OnceLock<RibbonInput>; SearchControl::ALL.len()] =
        [const { OnceLock::new() }; SearchControl::ALL.len()];
    FIELDS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, hint] = [0, 1, 3].map(|part| {
                ui.search_button
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read Search ribbon field from Wasm")
            });
            ribbon_input(ui, label, metrics, hint)
        })
    })
}

pub(super) fn word_paragraph_direction(right_to_left: bool) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; 2] = [const { OnceLock::new() }; 2];
    BUTTONS[usize::from(right_to_left)].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.word_paragraph_direction
                    .call(&mut ui.store, (u32::from(right_to_left), part))
                    .expect("read Word paragraph direction button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

pub(super) fn word_ruby_button(item: WordRubyControl, header: bool) -> &'static RibbonButton {
    static BUTTONS: [[OnceLock<RibbonButton>; WordRubyControl::ALL.len()]; 2] =
        [const { [const { OnceLock::new() }; WordRubyControl::ALL.len()] }; 2];
    BUTTONS[usize::from(header)][item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.word_ruby_spec
                    .call(&mut ui.store, (item as u32, part, header.into()))
                    .expect("read Word ruby button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

pub(super) fn word_ruby_alignments(supported: u32) -> impl Iterator<Item = WordRubyControl> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.word_ruby_alignments
            .call(&mut ui.store, supported)
            .expect("project Word ruby alignment options in Wasm")
    });
    ribbon_control_states(plan.to_le_bytes(), &WordRubyControl::ALL).map(|(item, _)| item)
}

pub(super) fn word_ruby_field(item: WordRubyControl, header: bool) -> &'static RibbonInput {
    static FIELDS: [[OnceLock<RibbonInput>; WordRubyControl::ALL.len()]; 2] =
        [const { [const { OnceLock::new() }; WordRubyControl::ALL.len()] }; 2];
    FIELDS[usize::from(header)][item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, hint] = [0, 1, 3].map(|part| {
                ui.word_ruby_spec
                    .call(&mut ui.store, (item as u32, part, header.into()))
                    .expect("read Word ruby field from Wasm")
            });
            ribbon_input(ui, label, metrics, hint)
        })
    })
}

pub(super) fn chart_trendline_controls(kind: u32, state: u32) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.chart_trendline_controls
            .call(&mut ui.store, (kind, state))
            .expect("build the chart trendline ribbon in Wasm")
    })
}

pub(super) fn chart_display_unit_rows(
    numeric_x: bool,
    editable: bool,
    configured: [bool; 2],
    named: [bool; 2],
) -> impl Iterator<Item = (usize, u32)> {
    let mask = |[x, y]: [bool; 2]| u32::from(x) | (u32::from(y) << 1);
    let plan = UI.with_borrow_mut(|ui| {
        ui.chart_display_unit_rows
            .call(
                &mut ui.store,
                (
                    mask([numeric_x, true]),
                    editable.into(),
                    mask(configured),
                    mask(named),
                ),
            )
            .expect("build the chart display unit ribbon in Wasm")
    });
    (0..2).filter_map(move |axis| {
        let row = (plan >> (axis * 8)) & 0xff;
        (row & crate::ui_abi::CHART_UNIT_ROW != 0).then_some((axis, row))
    })
}

pub(super) fn chart_display_unit_spec(item: ChartDisplayUnitControl) -> &'static RibbonInput {
    static FIELDS: [OnceLock<RibbonInput>; ChartDisplayUnitControl::COUNT] =
        [const { OnceLock::new() }; ChartDisplayUnitControl::COUNT];
    FIELDS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, hint] = [0, 1, 3].map(|part| {
                ui.chart_display_unit_spec
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read chart display unit controls from Wasm")
            });
            ribbon_input(ui, label, metrics, hint)
        })
    })
}

pub(super) struct ChartSourcePlan {
    pub range: &'static RibbonInput,
    pub editable: bool,
    pub grouped_series: bool,
    pub axis_labels: bool,
    // Present when editable, with a second input for the hole of a doughnut chart.
    pub pie_geometry: Option<bool>,
}

pub(super) fn chart_source_plan(
    kind: ChartSourceKind,
    grouped: bool,
    read_only: bool,
) -> ChartSourcePlan {
    use crate::ui_abi::{
        CHART_SOURCE_AXIS_LABELS, CHART_SOURCE_EDIT, CHART_SOURCE_FIRST_SLICE_ANGLE,
        CHART_SOURCE_GROUPED_SERIES, CHART_SOURCE_HOLE_SIZE,
    };
    use ChartSourceControl as C;
    let plan = UI.with_borrow_mut(|ui| {
        ui.chart_source_plan
            .call(
                &mut ui.store,
                (kind as u32, grouped.into(), read_only.into()),
            )
            .expect("build the chart source controls in Wasm")
    });
    let range = [
        C::Range,
        C::GroupedRange,
        C::ScatterRange,
        C::BubbleRange,
        C::PieRange,
        C::DoughnutRange,
    ]
    .into_iter()
    .find(|item| *item as u32 == plan & 0xff)
    .expect("Wasm returned a chart source field");
    ChartSourcePlan {
        range: chart_source_spec(range),
        editable: plan & CHART_SOURCE_EDIT != 0,
        grouped_series: plan & CHART_SOURCE_GROUPED_SERIES != 0,
        axis_labels: plan & CHART_SOURCE_AXIS_LABELS != 0,
        pie_geometry: (plan & CHART_SOURCE_FIRST_SLICE_ANGLE != 0)
            .then_some(plan & CHART_SOURCE_HOLE_SIZE != 0),
    }
}

pub(super) fn chart_source_spec(item: ChartSourceControl) -> &'static RibbonInput {
    static FIELDS: [OnceLock<RibbonInput>; ChartSourceControl::COUNT] =
        [const { OnceLock::new() }; ChartSourceControl::COUNT];
    FIELDS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics] = [0, 1].map(|part| {
                ui.chart_source_spec
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read chart source controls from Wasm")
            });
            ribbon_input(ui, label, metrics, 0)
        })
    })
}

#[test]
fn wasm_chart_source_fields_keep_the_ribbon_dimensions_and_range_hints() {
    use ChartSourceControl::*;
    let title = chart_source_spec(Title);
    assert_eq!(
        (title.width, title.height, title.text_size),
        (250, 32., 14.)
    );
    assert_eq!(title.padding, [5, 7]);
    for control in [FirstSliceAngle, HoleSize] {
        let field = chart_source_spec(control);
        assert_eq!(
            (field.width, field.text_size, field.padding),
            (48, 14., [4, 4])
        );
    }
    assert_eq!(chart_source_spec(SeriesLabels).width, 116);
    for control in [
        LabelValue,
        LabelCategory,
        LabelSeriesName,
        LabelXValue,
        LabelYValue,
        LabelBubbleSize,
    ] {
        let field = chart_source_spec(control);
        assert_eq!((field.height, field.text_size), (15., 13.));
    }
    use ChartSourceKind as K;
    for (kind, grouped, expected_series, label) in [
        (K::Other, false, false, "A3:B6 または名前"),
        (K::Other, true, false, "項目・各系列の値列を含む名前"),
        (K::Cartesian, false, false, "A3:B6 または名前"),
        (K::Scatter, false, false, "X列・Y列を含む名前"),
        (K::Scatter, true, true, "X列・Y列を含む名前"),
        (K::Bubble, true, true, "X列・Yとサイズの組を含む名前"),
        (K::Pie, true, false, "項目列・値列を含む名前"),
        (
            K::Doughnut,
            false,
            false,
            "項目列・各リングの値列を含む名前",
        ),
    ] {
        for read_only in [false, true] {
            let plan = chart_source_plan(kind, grouped, read_only);
            let field = plan.range;
            assert_eq!(field.label, label);
            assert_eq!(
                (field.width, field.text_size, field.padding),
                (250, 14., [5, 7])
            );
            assert_eq!(plan.editable, !read_only);
            assert_eq!(plan.grouped_series, expected_series);
            assert_eq!(
                plan.axis_labels,
                !read_only && matches!(kind, K::Scatter | K::Bubble | K::Cartesian)
            );
            assert_eq!(
                plan.pie_geometry,
                (!read_only && matches!(kind, K::Pie | K::Doughnut))
                    .then_some(matches!(kind, K::Doughnut))
            );
        }
    }
}

pub(super) fn home_font_search_spec() -> &'static RibbonInput {
    static FIELD: OnceLock<RibbonInput> = OnceLock::new();
    FIELD.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics] = [0, 1].map(|part| {
                ui.home_font_search_spec
                    .call(&mut ui.store, part)
                    .expect("read Home font search control from Wasm")
            });
            ribbon_input(ui, label, metrics, 0)
        })
    })
}

pub(super) fn chart_gradient_spec(item: usize) -> &'static RibbonInput {
    static FIELDS: [OnceLock<RibbonInput>; 10] = [const { OnceLock::new() }; 10];
    FIELDS[item].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, hint] = [0, 1, 3].map(|part| {
                ui.chart_gradient_spec
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read chart gradient controls from Wasm")
            });
            ribbon_input(ui, label, metrics, hint)
        })
    })
}

pub(super) fn chart_bubble_spec(item: usize) -> &'static RibbonInput {
    static FIELDS: [OnceLock<RibbonInput>; 6] = [const { OnceLock::new() }; 6];
    FIELDS[item].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics] = [0, 1].map(|part| {
                ui.chart_bubble_spec
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read bubble chart controls from Wasm")
            });
            ribbon_input(ui, label, metrics, 0)
        })
    })
}

pub(super) fn chart_bubble_states(editable: bool, by_area: bool, negative: bool) -> [bool; 4] {
    let states = UI.with_borrow_mut(|ui| {
        ui.chart_bubble_states
            .call(
                &mut ui.store,
                (editable.into(), by_area.into(), negative.into()),
            )
            .expect("read bubble chart control states from Wasm")
    });
    std::array::from_fn(|index| states & (1 << index) != 0)
}

#[test]
fn bundled_bubble_controls_keep_selection_in_read_only_charts() {
    let scale = chart_bubble_spec(1);
    assert_eq!(
        (&*scale.label, scale.width, scale.padding),
        ("倍率 %", 70, [3, 3])
    );
    assert_eq!(
        chart_bubble_states(true, true, false),
        [true, true, false, false]
    );
    assert_eq!(
        chart_bubble_states(false, false, true),
        [false, false, true, true]
    );
}

pub(super) fn word_table_panel_rows(active: usize, count: usize) -> std::ops::Range<usize> {
    word_table_view_rows(active, count, 0, 0)
}

pub(super) fn word_table_view_rows(active: usize, count: usize, height: u32, headers: usize) -> std::ops::Range<usize> {
    let bounds = UI.with_borrow_mut(|ui| {
        ui.word_table_panel_rows
            .call(&mut ui.store, (active as u32, count as u32, height, headers as u32))
            .expect("read Word table row window from Wasm")
    });
    bounds as u32 as usize..(bounds >> 32) as usize
}

pub(super) struct WordTablePanelSpec {
    pub label: String,
    pub cell_width: f32,
    pub cell_height: f32,
    pub row_label_width: f32,
    pub cell_text_size: f32,
    pub label_text_size: f32,
    pub cell_spacing: f32,
    pub heading_spacing: f32,
    pub selected: iced::Color,
    pub unselected: iced::Color,
    pub text: iced::Color,
    pub border: iced::Color,
    pub background: iced::Color,
}

pub(super) fn word_table_panel_spec() -> &'static WordTablePanelSpec {
    static SPEC: OnceLock<WordTablePanelSpec> = OnceLock::new();
    SPEC.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let mut part = |index| {
                ui.word_table_panel_spec
                    .call(&mut ui.store, index)
                    .expect("read Word table panel appearance from Wasm")
            };
            let label = part(0);
            let [
                width,
                height,
                row_width,
                cell_text,
                label_text,
                spacing,
                heading_spacing,
                _,
            ] = part(1).to_le_bytes();
            let [sr, sg, sb, ur, ug, ub, ..] = part(2).to_le_bytes();
            let [tr, tg, tb, br, bg, bb, ..] = part(3).to_le_bytes();
            let [r, g, b, ..] = part(4).to_le_bytes();
            let rgb = iced::Color::from_rgb8;
            WordTablePanelSpec {
                label: ui.text(label),
                cell_width: width.into(),
                cell_height: height.into(),
                row_label_width: row_width.into(),
                cell_text_size: cell_text.into(),
                label_text_size: label_text.into(),
                cell_spacing: spacing.into(),
                heading_spacing: heading_spacing.into(),
                selected: rgb(sr, sg, sb),
                unselected: rgb(ur, ug, ub),
                text: rgb(tr, tg, tb),
                border: rgb(br, bg, bb),
                background: rgb(r, g, b),
            }
        })
    })
}

#[test]
fn bundled_guest_defines_word_table_panel_appearance() {
    let spec = word_table_panel_spec();
    assert_eq!(spec.label, "表のセル");
    assert_eq!((spec.cell_width, spec.cell_height), (112., 28.));
    assert_eq!(spec.selected, iced::Color::from_rgb8(222, 237, 249));
    assert_ne!(spec.selected, spec.unselected);
    assert_eq!(word_table_panel_rows(6, 10), 5..9);
}

pub(super) struct WordInsertStates(u64);

impl WordInsertStates {
    pub(super) fn visible(&self, item: crate::ui_abi::WordInsertControl) -> bool {
        self.0 & u64::from(item.bit()) != 0
    }

    pub(super) fn enabled(&self, item: crate::ui_abi::WordInsertControl) -> bool {
        (self.0 >> 16) & u64::from(item.bit()) != 0
    }

    pub(super) fn selected(&self, item: crate::ui_abi::WordInsertControl) -> bool {
        (self.0 >> 32) & u64::from(item.bit()) != 0
    }
}

pub(super) fn word_insert_states(
    editable: bool,
    paragraph: bool,
    selected: u32,
) -> WordInsertStates {
    WordInsertStates(UI.with_borrow_mut(|ui| {
        ui.word_insert_states
            .call(&mut ui.store, (editable.into(), paragraph.into(), selected))
            .expect("read Word insert states from Wasm")
    }))
}

pub(super) fn word_insert_label(item: crate::ui_abi::WordInsertControl) -> &'static str {
    word_insert_text(item, false)
}

pub(super) fn word_insert_text(item: crate::ui_abi::WordInsertControl, hint: bool) -> &'static str {
    use crate::ui_abi::WordInsertControl;
    static LABELS: [[OnceLock<String>; 2]; WordInsertControl::ALL.len()] =
        [const { [const { OnceLock::new() }; 2] }; WordInsertControl::ALL.len()];
    LABELS[item as usize][usize::from(hint)].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let text = ui
                .word_insert_label
                .call(&mut ui.store, (item as u32, hint.into()))
                .expect("read Word insert label from Wasm");
            ui.text(text)
        })
    })
}

#[test]
fn bundled_word_insert_states_follow_paragraph_selection_and_editability() {
    use crate::ui_abi::WordInsertControl::*;
    let empty = word_insert_states(true, false, u32::MAX);
    assert!(empty.enabled(AppendParagraph) && empty.enabled(PageBreak));
    assert!(!empty.visible(KeepNext) && !empty.selected(KeepNext));
    assert!(empty.enabled(TableRows) && empty.visible(InsertTable));
    assert!(!empty.enabled(InsertTable));
    assert!(!empty.enabled(PasteTable));
    assert!(word_insert_states(true, true, 0).enabled(PasteTable));
    assert!(!word_insert_states(false, true, 0).enabled(PasteTable));
    assert_eq!(word_insert_label(PasteTable), "表貼付");
    assert!(word_insert_states(true, true, 0).enabled(InsertTable));
    assert!(!empty.enabled(InlinePicture));
    assert!(word_insert_states(true, true, 0).enabled(InlinePicture));
    assert!(!word_insert_states(false, true, 0).enabled(InlinePicture));
    assert_eq!(word_insert_label(InlinePicture), "行内画像");
    let current = word_insert_states(false, true, BreakBefore.bit() | KeepLines.bit());
    assert!(current.visible(WidowControl));
    assert!(!current.enabled(AppendParagraph) && !current.enabled(BreakBefore));
    assert!(!current.enabled(TableColumns) && !current.enabled(InsertTable));
    assert!(current.selected(BreakBefore) && current.selected(KeepLines));
    assert!(!current.selected(KeepNext));
    assert_eq!(word_insert_label(SuppressLineNumbers), "行番号を抑制");
    assert_eq!(word_insert_text(TableColumns, true), "列数");
}

pub(super) struct ChartAxisLabelRibbon {
    pub inputs: [RibbonInput; 4],
    pub toggles: [String; 3],
    pub axis_labels: [String; 4],
    pub axis_width: u32,
    pub checkbox_size: f32,
    pub title: String,
    pub angle_hint: String,
    pub spacing: [u32; 3],
}

pub(super) fn chart_axis_label_ribbon() -> &'static ChartAxisLabelRibbon {
    static RIBBON: OnceLock<ChartAxisLabelRibbon> = OnceLock::new();
    RIBBON.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let get = |ui: &mut UiRuntime, index, part| {
                ui.chart_axis_label_spec
                    .call(&mut ui.store, (index, part))
                    .expect("read chart axis label controls from Wasm")
            };
            let label = |ui: &mut UiRuntime, index| {
                let pointer = get(ui, index, 0);
                ui.text(pointer)
            };
            let inputs = std::array::from_fn(|index| {
                let text = get(ui, index as u32, 0);
                let metrics = get(ui, index as u32, 1);
                ribbon_input(ui, text, metrics, 0)
            });
            let metrics = get(ui, 7, 1).to_le_bytes();
            let spacing = get(ui, 0, 2).to_le_bytes();
            ChartAxisLabelRibbon {
                inputs,
                toggles: std::array::from_fn(|index| label(ui, index as u32 + 4)),
                axis_labels: std::array::from_fn(|index| label(ui, index as u32 + 7)),
                axis_width: u32::from(metrics[0]),
                checkbox_size: f32::from(metrics[6]),
                title: label(ui, 11),
                angle_hint: label(ui, 12),
                spacing: [spacing[0], spacing[1], spacing[2]].map(u32::from),
            }
        })
    })
}

pub(super) fn chart_axis_label_states(editable: bool, stacked: bool) -> [bool; 3] {
    UI.with_borrow_mut(|ui| {
        let flags = u32::from(editable) | (u32::from(stacked) << 1);
        let state = ui.chart_axis_label_spec
            .call(&mut ui.store, (13, flags))
            .expect("read chart axis label states from Wasm");
        [state & 1 != 0, state & 2 != 0, state & 4 != 0]
    })
}

#[test]
fn bundled_guest_disables_the_angle_when_chart_labels_are_stacked() {
    assert_eq!(chart_axis_label_states(true, false), [true, true, true]);
    assert_eq!(chart_axis_label_states(true, true), [true, false, false]);
    assert_eq!(chart_axis_label_states(false, false), [false, false, true]);
    assert_eq!(chart_axis_label_states(false, true), [false, false, false]);
    assert_eq!(chart_axis_label_ribbon().toggles[0], "縦積み");
    assert_eq!(chart_axis_label_ribbon().inputs[0].width, 104);
}

pub(super) fn chart_scatter_styles() -> &'static [(String, String); 5] {
    static STYLES: OnceLock<[(String, String); 5]> = OnceLock::new();
    STYLES.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            std::array::from_fn(|index| {
                let [label, value] = [0, 1].map(|part| {
                    let text = ui
                        .chart_scatter_spec
                        .call(&mut ui.store, (index as u32, part))
                        .expect("read scatter style from Wasm");
                    ui.text(text)
                });
                (label, value)
            })
        })
    })
}

pub(super) struct ChartFilledPointSpec {
    pub fields: [RibbonInput; 5],
    pub headings: [String; 2],
    pub apply: RibbonButton,
    pub dash_picker: RibbonInput,
}

pub(super) fn chart_filled_point_spec(bubble: bool) -> &'static ChartFilledPointSpec {
    static SPECS: [OnceLock<ChartFilledPointSpec>; 2] = [const { OnceLock::new() }; 2];
    SPECS[usize::from(bubble)].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let read = |ui: &mut UiRuntime, index, part| {
                ui.chart_filled_point_spec
                    .call(&mut ui.store, (u32::from(bubble), index, part))
                    .expect("read chart point styles from Wasm")
            };
            let input = |ui: &mut UiRuntime, index| {
                let [label, metrics, hint] = [0, 1, 2].map(|part| read(ui, index, part));
                ribbon_input(ui, label, metrics, hint)
            };
            let [label, metrics, icon] = [0, 1, 2].map(|part| read(ui, 7, part));
            ChartFilledPointSpec {
                fields: std::array::from_fn(|index| input(ui, index as u32)),
                headings: [5, 6].map(|index| {
                    let label = read(ui, index, 0);
                    ui.text(label)
                }),
                apply: ui.ribbon_button(label, metrics, icon),
                dash_picker: input(ui, 8),
            }
        })
    })
}

#[test]
fn filled_point_controls_keep_chart_specific_labels_and_shared_dimensions() {
    let bars = chart_filled_point_spec(false);
    let bubbles = chart_filled_point_spec(true);
    assert_eq!(
        bars.headings.each_ref().map(String::as_str),
        ["棒ごとの塗り", "選択した棒の輪郭線"],
    );
    assert_eq!(
        bubbles.headings.each_ref().map(String::as_str),
        ["バブルごとの塗り", "選択したバブルの輪郭線"],
    );
    assert_eq!(
        (&*bars.fields[0].label, &*bubbles.fields[0].label),
        ("棒番号", "点番号"),
    );
    for spec in [bars, bubbles] {
        assert_eq!(spec.apply.label, "適用");
        assert_eq!(spec.dash_picker.width, 105);
        assert_eq!(
            spec.fields.each_ref().map(|field| field.width),
            [49, 94, 94, 49, 116],
        );
        assert!(spec
            .fields
            .iter()
            .all(|field| field.text_size == 11. && field.padding == [3, 3]));
    }
}

pub(super) fn chart_scatter_field() -> &'static RibbonInput {
    static FIELD: OnceLock<RibbonInput> = OnceLock::new();
    FIELD.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, placeholder] = [0, 1, 3].map(|part| {
                ui.chart_scatter_spec
                    .call(&mut ui.store, (5, part))
                    .expect("read scatter field from Wasm")
            });
            ribbon_input(ui, label, metrics, placeholder)
        })
    })
}

#[test]
fn bundled_scatter_picker_exposes_all_file_format_values() {
    assert_eq!(
        chart_scatter_styles()
            .each_ref()
            .map(|(_, value)| value.as_str()),
        ["marker", "line", "lineMarker", "smooth", "smoothMarker"]
    );
    let field = chart_scatter_field();
    assert_eq!(
        (&*field.label, &*field.hint, field.width),
        ("散布図の表示形式", "表示形式", 120)
    );
}

#[test]
fn bundled_chart_gradient_fields_include_rectangular_focus_help() {
    assert_eq!(chart_gradient_spec(0).label, "プロット領域のグラデーション");
    let focus = chart_gradient_spec(5);
    assert_eq!((focus.label.as_str(), focus.width), ("焦点 (%)", 93));
    assert!(focus.hint.contains("20%,30%,40%,10%"));
    let series_focus = chart_gradient_spec(9);
    assert_eq!(series_focus.hint, focus.hint);
    assert_eq!((series_focus.width, series_focus.text_size), (92, 11.));
}

#[test]
fn bundled_chart_display_unit_ribbon_tracks_both_numeric_axes() {
    use crate::ui_abi::*;
    let rows: Vec<_> = chart_display_unit_rows(false, true, [false; 2], [false; 2]).collect();
    assert_eq!(rows, [(1, CHART_UNIT_ROW | CHART_UNIT_EDIT)]);
    let rows: Vec<_> = chart_display_unit_rows(true, true, [true; 2], [false, true]).collect();
    let enabled = CHART_UNIT_ROW | CHART_UNIT_EDIT | CHART_UNIT_TOGGLE;
    assert_eq!(
        rows,
        [
            (0, enabled),
            (1, enabled | CHART_UNIT_CHECKED | CHART_UNIT_EDIT_NAME)
        ]
    );
    let rows: Vec<_> = chart_display_unit_rows(true, false, [true; 2], [true, false]).collect();
    assert_eq!(
        rows,
        [
            (0, CHART_UNIT_ROW | CHART_UNIT_CHECKED),
            (1, CHART_UNIT_ROW)
        ]
    );
    assert_eq!(
        chart_display_unit_spec(ChartDisplayUnitControl::Name).label,
        "既定の単位名"
    );
}

pub(super) fn chart_trendline_spec(item: TrendlineControl) -> &'static RibbonInput {
    static FIELDS: [OnceLock<RibbonInput>; TrendlineControl::ALL.len()] =
        [const { OnceLock::new() }; TrendlineControl::ALL.len()];
    FIELDS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, hint] = [0, 1, 3].map(|part| {
                ui.chart_trendline_spec
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read chart trendline controls from Wasm")
            });
            ribbon_input(ui, label, metrics, if hint == 0 { label } else { hint })
        })
    })
}

pub(super) fn sheet_ruby_controls(state: u32) -> impl Iterator<Item = (SheetRubyControl, bool)> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.sheet_ruby_controls
            .call(&mut ui.store, state)
            .expect("build the spreadsheet ruby ribbon in Wasm")
    });
    ribbon_control_states(plan.to_le_bytes(), &SheetRubyControl::ALL)
}

pub(super) fn ruby_neighbor(
    candidates: impl Iterator<Item = (u32, u32)>,
    cursor: (u32, u32),
    forward: bool,
) -> Option<(u32, u32)> {
    ruby_neighbor_with(candidates.map(|cell| (cell, cell)), cursor, forward)
}

pub(super) fn ruby_neighbor_with<T>(
    mut candidates: impl Iterator<Item = ((u32, u32), T)>,
    cursor: (u32, u32),
    forward: bool,
) -> Option<T> {
    use crate::ui_abi::RUBY_POSITION_BATCH;
    let pack = |(row, col)| (u64::from(row) << 32) | u64::from(col);
    let mut buffer = [0; RUBY_POSITION_BATCH * 8];
    let mut batch = Vec::with_capacity(RUBY_POSITION_BATCH);
    let mut best = 0;
    let mut result = None;
    loop {
        batch.extend(candidates.by_ref().take(RUBY_POSITION_BATCH));
        if batch.is_empty() {
            return result;
        }
        for (slot, &(cell, _)) in buffer.chunks_exact_mut(8).zip(&batch) {
            slot.copy_from_slice(&pack(cell).to_le_bytes());
        }
        let next = UI.with_borrow_mut(|ui| {
            ui.memory
                .write(
                    &mut ui.store,
                    ui.ruby_positions_buffer,
                    &buffer[..batch.len() * 8],
                )
                .expect("send visible cells with readings to Wasm");
            ui.ruby_neighbor
                .call(
                    &mut ui.store,
                    (batch.len() as u32, pack(cursor), forward.into(), best),
                )
                .expect("select adjacent cell with a reading in Wasm")
        });
        if next != best {
            result = batch
                .drain(..)
                .find_map(|(cell, value)| (pack(cell) == next).then_some(value));
            best = next;
        }
        batch.clear();
    }
}

pub(super) fn ruby_range_neighbor(
    ranges: impl Iterator<Item = (usize, usize)>,
    current_start: Option<usize>,
    forward: bool,
) -> Option<(usize, usize)> {
    // Compare the range start first and keep the end as part of the result.
    // The cursor sits just outside all ranges with the current start.
    let cursor = match current_start {
        Some(start) => (
            u32::try_from(start).ok()?,
            if forward { u32::MAX } else { 0 },
        ),
        None if forward => (0, 0),
        None => (u32::MAX, u32::MAX),
    };
    let candidates = ranges
        .filter_map(|(start, end)| Some((u32::try_from(start).ok()?, u32::try_from(end).ok()?)));
    ruby_neighbor(candidates, cursor, forward).map(|(start, end)| (start as usize, end as usize))
}

pub(super) fn sheet_ruby_emphasis_labels() -> &'static [String; 5] {
    static LABELS: OnceLock<[String; 5]> = OnceLock::new();
    LABELS.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            [4, 5, 6, 7, 8].map(|part| {
                let label = ui
                    .sheet_ruby_spec
                    .call(&mut ui.store, (SheetRubyControl::Emphasis as u32, part))
                    .expect("read spreadsheet ruby emphasis label in Wasm");
                ui.text(label)
            })
        })
    })
}

pub(super) fn sheet_ruby_button(item: SheetRubyControl) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; SheetRubyControl::ALL.len()] =
        [const { OnceLock::new() }; SheetRubyControl::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.sheet_ruby_spec
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read spreadsheet ruby button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

pub(super) fn name_control_state(item: crate::ui_abi::NameControl, state: u32) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.name_control_state
            .call(&mut ui.store, (item as u32, state))
            .expect("project name controls in Wasm")
    })
}
pub(super) fn name_button(item: crate::ui_abi::NameControl) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; crate::ui_abi::NameControl::ALL.len()] =
        [const { OnceLock::new() }; crate::ui_abi::NameControl::ALL.len()];
    BUTTONS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, icon] = [0, 1, 2].map(|part| {
                ui.name_control_spec
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read name button from Wasm")
            });
            ui.ribbon_button(label, metrics, icon)
        })
    })
}
pub(super) fn name_field(item: crate::ui_abi::NameControl) -> &'static RibbonInput {
    static FIELDS: [OnceLock<RibbonInput>; crate::ui_abi::NameControl::ALL.len()] =
        [const { OnceLock::new() }; crate::ui_abi::NameControl::ALL.len()];
    FIELDS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, hint] = [0, 1, 3].map(|part| {
                ui.name_control_spec
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read name field from Wasm")
            });
            ribbon_input(ui, label, metrics, hint)
        })
    })
}

pub(super) fn sheet_ruby_field(item: SheetRubyControl) -> &'static RibbonInput {
    static FIELDS: [OnceLock<RibbonInput>; SheetRubyControl::ALL.len()] =
        [const { OnceLock::new() }; SheetRubyControl::ALL.len()];
    FIELDS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [label, metrics, hint] = [0, 1, 3].map(|part| {
                ui.sheet_ruby_spec
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read spreadsheet ruby input from Wasm")
            });
            ribbon_input(ui, label, metrics, hint)
        })
    })
}

pub(super) struct SheetRubyPreview {
    pub width: u32,
    pub height: u32,
    pub padding: [u16; 2],
    pub row_gap: u32,
    pub preview_gap: u32,
    pub text_size: f32,
    pub invalid_parent: String,
    pub missing_cell: String,
    pub compact_hint: String,
    pub print_size_hint: String,
    pub label: String,
}

pub(super) fn ribbon_range_reveal(start: f32, end: f32, offset: f32, width: f32, content: f32) -> f32 {
    UI.with_borrow_mut(|ui| {
        ui.range_reveal
            .call(&mut ui.store, (start, end, offset, width, content))
            .expect("reveal a ribbon group in Wasm")
    })
}

pub(super) fn sheet_ruby_preview() -> &'static SheetRubyPreview {
    static PREVIEW: OnceLock<SheetRubyPreview> = OnceLock::new();
    PREVIEW.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [metrics, invalid_parent, missing_cell, compact_hint, label, print_size_hint] =
                [0, 1, 2, 3, 4, 5].map(|part| {
                    ui.sheet_ruby_spec
                        .call(
                            &mut ui.store,
                            (crate::ui_abi::SHEET_RUBY_PREVIEW_SPEC, part),
                        )
                        .expect("read spreadsheet ruby preview from Wasm")
                });
            let [width, height, top, side, row_gap, preview_gap, text_size, _] =
                metrics.to_le_bytes();
            SheetRubyPreview {
                width: width.into(),
                height: height.into(),
                padding: [top.into(), side.into()],
                row_gap: row_gap.into(),
                preview_gap: preview_gap.into(),
                text_size: text_size.into(),
                invalid_parent: ui.text(invalid_parent),
                missing_cell: ui.text(missing_cell),
                compact_hint: ui.text(compact_hint),
                print_size_hint: ui.text(print_size_hint),
                label: ui.text(label),
            }
        })
    })
}

pub(super) fn sheet_ruby_options(item: SheetRubyControl) -> [&'static str; 4] {
    static OPTIONS: [OnceLock<[String; 4]>; SheetRubyControl::ALL.len()] =
        [const { OnceLock::new() }; SheetRubyControl::ALL.len()];
    OPTIONS[item as usize]
        .get_or_init(|| {
            UI.with_borrow_mut(|ui| {
                [4, 5, 6, 7].map(|part| {
                    let descriptor = ui
                        .sheet_ruby_spec
                        .call(&mut ui.store, (item as u32, part))
                        .expect("read spreadsheet ruby option from Wasm");
                    ui.text(descriptor)
                })
            })
        })
        .each_ref()
        .map(String::as_str)
}

pub(super) fn view_groups(kind: Kind, flags: u32) -> impl Iterator<Item = ViewGroup> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.view_groups
            .call(&mut ui.store, (document_kind_code(kind) as u32, flags))
            .expect("build View ribbon groups in Wasm")
    });
    (0..ViewGroup::ALL.len())
        .map(move |index| (plan >> (index * 4)) as usize & 15)
        .take_while(|&entry| entry != 0)
        .map(|entry| ViewGroup::ALL[entry - 1])
}

pub(super) fn view_commands(
    kind: Kind,
    flags: u32,
    (rows, columns): (u32, u32),
) -> impl Iterator<Item = (ViewButton, bool, bool)> {
    use crate::ui_abi::view_flags::*;
    let plan = UI.with_borrow_mut(|ui| {
        ui.view_commands
            .call(
                &mut ui.store,
                (document_kind_code(kind) as u32, flags, rows, columns),
            )
            .expect("build View ribbon in Wasm")
    });
    plan.to_le_bytes()
        .into_iter()
        .take_while(|&entry| entry != 0)
        .map(|entry| {
            (
                ViewButton::ALL[(entry & COMMAND_MASK) as usize - 1],
                entry & ENABLED != 0,
                entry & SELECTED != 0,
            )
        })
}

pub(super) fn header_button(item: HeaderItem) -> &'static HeaderButton {
    static BUTTONS: [OnceLock<HeaderButton>; HeaderItem::Preview as usize] =
        [const { OnceLock::new() }; HeaderItem::Preview as usize];
    BUTTONS[item as usize - 1].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let mut read_text = |tooltip| {
                let descriptor = ui
                    .header_text
                    .call(&mut ui.store, (item as i32, tooltip))
                    .expect("read header label in Wasm");
                ui.text(descriptor)
            };
            let label = read_text(0);
            let tooltip = read_text(1);
            let [width, height, icon_size, text_size, top, side, _, _] = ui
                .header_metrics
                .call(&mut ui.store, item as i32)
                .expect("read header dimensions in Wasm")
                .to_le_bytes();
            #[cfg(test)]
            let icon = {
                let descriptor = ui
                    .header_icon
                    .call(&mut ui.store, item as i32)
                    .expect("read header icon in Wasm");
                let (icon, remainder) = ui.bytes(descriptor).as_chunks();
                assert!(remainder.is_empty(), "complete icon commands");
                icon.to_vec()
            };
            let descriptor = ui
                .header_raster
                .call(&mut ui.store, item as i32)
                .expect("rasterize header icon in Wasm");
            HeaderButton {
                label,
                tooltip,
                width,
                height,
                icon_size,
                text_size,
                padding: [top, side],
                #[cfg(test)]
                icon,
                raster: ui.icon_handle(descriptor),
            }
        })
    })
}

thread_local! {
    static UI: RefCell<UiRuntime> = RefCell::new(UiRuntime::load().expect("load bundled Wxele UI module"));
}

fn document_kind_code(kind: Kind) -> i32 {
    match kind {
        Kind::Spreadsheet => 0,
        Kind::Document => 1,
        Kind::Presentation => 2,
    }
}

pub(super) fn ribbon_visibility(
    kind: Kind,
    chart: bool,
    picture: bool,
    shape: bool,
    chart_sheet: bool,
) -> u32 {
    let context = ((i32::from(chart) * 0b11) << 10)
        | (i32::from(picture) << 12)
        | (i32::from(shape) << 13)
        | (i32::from(chart_sheet) * crate::ui_abi::RIBBON_CHART_SHEET);
    UI.with_borrow_mut(|ui| {
        ui.visibility
            .call(&mut ui.store, (document_kind_code(kind), context))
            .expect("project ribbon tabs in Wasm") as u32
    })
}

fn ordered_codes(plan: u64) -> impl Iterator<Item = u64> {
    (0..15)
        .map(move |index| (plan >> (index * 4)) & 15)
        .take_while(|code| *code != 0)
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct HomeNumberFormat {
    pub(super) label: String,
    pub(super) code: String,
}

impl std::fmt::Display for HomeNumberFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

pub(super) fn home_number_formats() -> &'static [HomeNumberFormat] {
    static FORMATS: OnceLock<Vec<HomeNumberFormat>> = OnceLock::new();
    FORMATS.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            (0..)
                .map_while(|index| {
                    let label = ui
                        .home_number_format
                        .call(&mut ui.store, (index, 0))
                        .expect("read number format label from Wasm");
                    if label == 0 {
                        return None;
                    }
                    let code = ui
                        .home_number_format
                        .call(&mut ui.store, (index, 1))
                        .expect("read number format code from Wasm");
                    Some(HomeNumberFormat {
                        label: ui.text(label),
                        code: ui.text(code),
                    })
                })
                .collect()
        })
    })
}

pub(super) struct SheetHomeFormatSpec {
    pub field: RibbonInput,
    pub mixed: String,
    pub custom: String,
    pub appearance: String,
    pub appearance_hint: String,
    pub details: String,
    pub group: String,
    pub clear: String,
    pub clear_hint: String,
}

pub(super) fn sheet_home_format_spec() -> &'static SheetHomeFormatSpec {
    static SPEC: OnceLock<SheetHomeFormatSpec> = OnceLock::new();
    SPEC.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [
                metrics,
                label,
                mixed,
                custom,
                appearance,
                hint,
                details,
                group,
                clear,
                clear_hint,
            ] = std::array::from_fn(|part| {
                ui.sheet_home_format_spec
                    .call(&mut ui.store, part as u32)
                    .expect("read sheet Home controls from Wasm")
            });
            SheetHomeFormatSpec {
                field: ribbon_input(ui, label, metrics, 0),
                mixed: ui.text(mixed),
                custom: ui.text(custom),
                appearance: ui.text(appearance),
                appearance_hint: ui.text(hint),
                details: ui.text(details),
                group: ui.text(group),
                clear: ui.text(clear),
                clear_hint: ui.text(clear_hint),
            }
        })
    })
}

pub(super) fn sheet_home_format_state(
    read_only: bool,
    chart_sheet: bool,
    has_range: bool,
    has_format: bool,
) -> (bool, bool) {
    use crate::ui_abi::*;
    let flags = u32::from(read_only) * HOME_READ_ONLY | u32::from(has_range) * HOME_CELL_RANGE;
    let state = UI.with_borrow_mut(|ui| {
        ui.sheet_home_format_state
            .call(
                &mut ui.store,
                (flags, u32::from(chart_sheet), u32::from(has_format)),
            )
            .expect("read sheet Home control state from Wasm")
    });
    (
        state & SHEET_HOME_FORMAT_EDITABLE != 0,
        state & SHEET_HOME_FORMAT_MIXED != 0,
    )
}

pub(super) fn cell_layout_picker(
    item: crate::ui_abi::CellLayoutPicker,
) -> &'static (RibbonInput, Vec<String>) {
    static PICKERS: [OnceLock<(RibbonInput, Vec<String>)>; 5] = [const { OnceLock::new() }; 5];
    PICKERS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let mut part = |part| {
                ui.cell_layout_picker_spec
                    .call(&mut ui.store, (item as u32, part))
                    .expect("read cell layout picker from Wasm")
            };
            let [label, metrics] = [0, 1].map(&mut part);
            let choices = (2..)
                .map(part)
                .take_while(|&label| label != 0)
                .collect::<Vec<_>>();
            (
                ribbon_input(ui, label, metrics, 0),
                choices.into_iter().map(|label| ui.text(label)).collect(),
            )
        })
    })
}

pub(super) fn cell_layout_rotation_degrees(rotation: u16) -> Option<i32> {
    let angle = UI.with_borrow_mut(|ui| {
        ui.cell_layout_rotation_degrees
            .call(&mut ui.store, u32::from(rotation))
            .expect("read cell rotation angle from Wasm")
    });
    (angle != i32::MIN).then_some(angle)
}

pub(super) struct SheetDimensionSpec {
    pub labels: [String; 2],
    pub group: String,
    pub defaults: String,
    pub autofit: [String; 2],
    pub field: RibbonInput,
    pub label_size: f32,
    pub spacing: f32,
}

pub(super) fn sheet_dimension_spec() -> &'static SheetDimensionSpec {
    static SPEC: OnceLock<SheetDimensionSpec> = OnceLock::new();
    SPEC.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let [metrics, row, column, group, defaults, fit_row, fit_column] =
                std::array::from_fn(|part| {
                    ui.sheet_dimension_spec
                        .call(&mut ui.store, part as u32)
                        .expect("read sheet dimensions from Wasm")
                });
            let [_, _, label_size, _, _, _, spacing, _] = metrics.to_le_bytes();
            SheetDimensionSpec {
                labels: [ui.text(row), ui.text(column)],
                group: ui.text(group),
                defaults: ui.text(defaults),
                autofit: [ui.text(fit_row), ui.text(fit_column)],
                field: ribbon_input(ui, 0, metrics, 0),
                label_size: f32::from(label_size),
                spacing: f32::from(spacing),
            }
        })
    })
}

pub(super) fn sheet_dimension_state(
    read_only: bool,
    chart_sheet: bool,
    drafts: [bool; 2],
) -> (bool, [bool; 2]) {
    use crate::ui_abi::*;
    let drafts = u32::from(drafts[0]) | (u32::from(drafts[1]) << 1);
    let state = UI.with_borrow_mut(|ui| {
        ui.sheet_dimension_state
            .call(
                &mut ui.store,
                (u32::from(read_only), u32::from(chart_sheet), drafts),
            )
            .expect("read sheet dimension state from Wasm")
    });
    (
        state & SHEET_DIMENSION_EDIT != 0,
        [SHEET_DIMENSION_APPLY_ROW, SHEET_DIMENSION_APPLY_COLUMN].map(|bit| state & bit != 0),
    )
}

pub(super) fn cell_appearance_samples() -> &'static [(crate::ui_abi::CellAppearance, String)] {
    use crate::ui_abi::CellAppearance;
    static SAMPLES: OnceLock<Vec<(CellAppearance, String)>> = OnceLock::new();
    SAMPLES.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let order = ui
                .cell_appearance_order
                .call(&mut ui.store, ())
                .expect("read cell appearance order from Wasm");
            order
                .to_le_bytes()
                .into_iter()
                .take_while(|&item| item != 0)
                .map(|item| {
                    let label = ui
                        .cell_appearance_label
                        .call(&mut ui.store, u32::from(item))
                        .expect("read cell appearance label from Wasm");
                    (CellAppearance::ALL[usize::from(item) - 1], ui.text(label))
                })
                .collect()
        })
    })
}

pub(super) fn cell_underline_labels() -> &'static [String; crate::ui_abi::CELL_UNDERLINES.len()] {
    static LABELS: OnceLock<[String; crate::ui_abi::CELL_UNDERLINES.len()]> = OnceLock::new();
    LABELS.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            std::array::from_fn(|index| {
                let label = ui
                    .cell_underline_label
                    .call(&mut ui.store, index as u32)
                    .expect("read cell underline label from Wasm");
                ui.text(label)
            })
        })
    })
}

pub(super) fn cell_color_swatches(text: bool) -> &'static [(String, [u8; 3])] {
    type Swatches = OnceLock<Vec<(String, [u8; 3])>>;
    static SWATCHES: [Swatches; 2] = [OnceLock::new(), OnceLock::new()];
    SWATCHES[usize::from(text)].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            (0..)
                .map_while(|index| {
                    let color = ui
                        .cell_color_swatch
                        .call(&mut ui.store, (index, 0, i32::from(text)))
                        .expect("read cell palette color from Wasm");
                    if color == 0 {
                        return None;
                    }
                    let [r, g, b, ..] = color.to_le_bytes();
                    let label = ui
                        .cell_color_swatch
                        .call(&mut ui.store, (index, 1, i32::from(text)))
                        .expect("read cell palette label from Wasm");
                    Some((ui.text(label), [r, g, b]))
                })
                .collect()
        })
    })
}

pub(super) fn ribbon_home_formats(
    kind: Kind,
    group: HomeFormatGroup,
) -> impl Iterator<Item = HomeFormat> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.home_formats
            .call(&mut ui.store, (document_kind_code(kind), group as i32))
            .expect("build Home formatting ribbon in Wasm")
    });
    plan.to_le_bytes()
        .into_iter()
        .take_while(|code| *code != 0)
        .map(|code| HomeFormat::ALL[usize::from(code) - 1])
}

#[derive(Clone, Copy)]
pub(super) struct HomeFormatStates(u64);

impl HomeFormatStates {
    pub fn button(self, item: HomeFormat) -> (bool, bool, bool) {
        use crate::ui_abi::{HOME_ENABLED, HOME_MIXED, HOME_SELECTED, HOME_STATE_BITS};
        let state = self.0 >> ((item as usize - 1) * HOME_STATE_BITS);
        (
            state & HOME_ENABLED != 0,
            state & HOME_SELECTED != 0,
            state & HOME_MIXED != 0,
        )
    }
}

pub(super) fn home_format_states(
    kind: Kind,
    flags: u32,
    horizontal: Option<HomeFormat>,
    vertical: Option<HomeFormat>,
) -> HomeFormatStates {
    let encode = |alignment: Option<HomeFormat>| alignment.map_or(0, |item| item as u32);
    UI.with_borrow_mut(|ui| {
        HomeFormatStates(
            ui.home_format_states
                .call(
                    &mut ui.store,
                    (
                        document_kind_code(kind),
                        flags,
                        encode(horizontal),
                        encode(vertical),
                    ),
                )
                .expect("project Home formatting states in Wasm"),
        )
    })
}

pub(super) fn ruby_controls(
    editable: bool,
    selected: bool,
    existing: bool,
    reading: bool,
    previous: bool,
    next: bool,
) -> u32 {
    UI.with_borrow_mut(|ui| {
        ui.ruby_controls
            .call(
                &mut ui.store,
                (
                    editable.into(),
                    selected.into(),
                    existing.into(),
                    reading.into(),
                    previous.into(),
                    next.into(),
                ),
            )
            .expect("project ruby controls in Wasm")
    })
}

pub(super) fn home_format_button(item: HomeFormat) -> &'static RibbonButton {
    static BUTTONS: [OnceLock<RibbonButton>; HomeFormat::ALL.len()] =
        [const { OnceLock::new() }; HomeFormat::ALL.len()];
    BUTTONS[item as usize - 1].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let item = item as i32;
            let label = ui
                .home_format_text
                .call(&mut ui.store, item)
                .expect("read Home formatting label from Wasm");
            let metrics = ui
                .home_format_metrics
                .call(&mut ui.store, item)
                .expect("read Home formatting dimensions from Wasm");
            let icon = ui
                .home_format_icon
                .call(&mut ui.store, item)
                .expect("read Home formatting icon from Wasm");
            ui.ribbon_button(label, metrics, icon)
        })
    })
}

pub(super) fn ribbon_word_decorations(
    kind: Kind,
    has_selection: bool,
    read_only: bool,
) -> (bool, impl Iterator<Item = WordDecoration>) {
    use WordDecoration::*;
    let plan = UI.with_borrow_mut(|ui| {
        ui.word_decorations
            .call(
                &mut ui.store,
                (
                    document_kind_code(kind),
                    has_selection.into(),
                    read_only.into(),
                ),
            )
            .expect("build Word decoration controls in Wasm")
    });
    let items = ordered_codes(plan).map(|code| match code {
        1 => DoubleStrike,
        2 => ClearDoubleStrike,
        3 => Highlight,
        4 => UnderlineColor,
        5 => Position,
        7 => HorizontalInVertical,
        8 => ClearHorizontalInVertical,
        9 => CharacterSpacing,
        11 => UnderlineStyle,
        _ => panic!("unknown Word decoration command"),
    });
    (plan & WORD_DECORATION_ENABLED != 0, items)
}

pub(super) struct WordDecorationControl {
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub icon_size: u8,
    pub text_size: u32,
    pub padding: [u16; 2],
    pub column_gap: u32,
    #[cfg(test)]
    pub icon: Vec<[u8; 5]>,
    pub raster: Option<iced::widget::image::Handle>,
}

pub(super) fn word_decoration_control(item: WordDecoration) -> &'static WordDecorationControl {
    const COUNT: usize = WordDecoration::UnderlineStyle as usize + 1;
    static CONTROLS: [OnceLock<WordDecorationControl>; COUNT] = [const { OnceLock::new() }; COUNT];
    CONTROLS[item as usize].get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let descriptor = ui
                .word_decoration_text
                .call(&mut ui.store, item as i32)
                .expect("read Word decoration label from Wasm");
            let [
                width,
                height,
                icon_size,
                text_size,
                top,
                side,
                column_gap,
                _,
            ] = ui
                .word_decoration_metrics
                .call(&mut ui.store, item as i32)
                .expect("read Word decoration dimensions from Wasm")
                .to_le_bytes();
            let icon = ui
                .word_decoration_icon
                .call(&mut ui.store, item as i32)
                .expect("read Word decoration icon from Wasm");
            let (icon, remainder) = ui.bytes(icon).as_chunks();
            assert!(remainder.is_empty(), "complete icon commands");
            let icon = icon.to_vec();
            let raster = (!icon.is_empty()).then(|| ui.rasterize_ribbon_icon(&icon));
            WordDecorationControl {
                label: ui.text(descriptor),
                width: width.into(),
                height: height.into(),
                icon_size,
                text_size: text_size.into(),
                padding: [top.into(), side.into()],
                column_gap: column_gap.into(),
                #[cfg(test)]
                icon,
                raster,
            }
        })
    })
}

#[test]
fn bundled_word_spacing_control_and_hint_load() {
    assert_eq!(
        word_decoration_control(WordDecoration::CharacterSpacing).label,
        "字間 pt"
    );
    assert!(
        word_decoration_control(WordDecoration::CharacterSpacingHint)
            .label
            .contains("Enter")
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WordDecorationValue {
    Highlight(String),
    UnderlineColor([u8; 3]),
    UnderlineStyle(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WordDecorationOption {
    label: String,
    value: WordDecorationValue,
}

impl std::fmt::Display for WordDecorationOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

impl WordDecorationOption {
    pub(super) fn underline_style(&self) -> Option<&str> {
        match &self.value {
            WordDecorationValue::UnderlineStyle(name) => Some(name),
            _ => None,
        }
    }

    pub(super) fn format(&'static self) -> crate::formats::word_headers::Format {
        use crate::formats::word_headers::Format;
        match &self.value {
            WordDecorationValue::Highlight(name) => Format::Highlight(name),
            WordDecorationValue::UnderlineColor(rgb) => Format::VisibleUnderlineColor(*rgb),
            WordDecorationValue::UnderlineStyle(name) => Format::UnderlineStyle(name.clone()),
        }
    }
}

pub(super) fn word_decoration_options(item: WordDecoration) -> &'static [WordDecorationOption] {
    static HIGHLIGHT: OnceLock<Vec<WordDecorationOption>> = OnceLock::new();
    static UNDERLINE: OnceLock<Vec<WordDecorationOption>> = OnceLock::new();
    static UNDERLINE_STYLE: OnceLock<Vec<WordDecorationOption>> = OnceLock::new();
    let cache = match item {
        WordDecoration::Highlight => &HIGHLIGHT,
        WordDecoration::UnderlineColor => &UNDERLINE,
        WordDecoration::UnderlineStyle => &UNDERLINE_STYLE,
        _ => return &[],
    };
    cache.get_or_init(|| {
        UI.with_borrow_mut(|ui| {
            let mut options = Vec::new();
            for index in 0.. {
                let args = (item as i32, index);
                let label = ui
                    .word_decoration_option_label
                    .call(&mut ui.store, args)
                    .expect("read Word decoration option label from Wasm");
                if label == 0 {
                    break;
                }
                let value = ui
                    .word_decoration_option_value
                    .call(&mut ui.store, args)
                    .expect("read Word decoration option value from Wasm");
                let value = match item {
                    WordDecoration::Highlight => WordDecorationValue::Highlight(ui.text(value)),
                    WordDecoration::UnderlineStyle => {
                        WordDecorationValue::UnderlineStyle(ui.text(value))
                    }
                    WordDecoration::UnderlineColor => {
                        let [_, red, green, blue] = (value as u32).to_be_bytes();
                        WordDecorationValue::UnderlineColor([red, green, blue])
                    }
                    _ => unreachable!(),
                };
                options.push(WordDecorationOption {
                    label: ui.text(label),
                    value,
                });
            }
            options
        })
    })
}

pub(super) fn ribbon_sections(
    kind: Kind,
    available: impl IntoIterator<Item = SectionGroup>,
) -> impl Iterator<Item = SectionGroup> {
    let available = available
        .into_iter()
        .fold(0, |mask, group| mask | (1 << group as i32));
    let plan = UI.with_borrow_mut(|ui| {
        ui.sections
            .call(&mut ui.store, (document_kind_code(kind), available))
            .expect("build section-specific Page Layout groups in Wasm")
    });
    ordered_codes(plan).map(SectionGroup::from_code)
}

pub(super) fn ribbon_print(
    kind: Kind,
    partial_breaks: bool,
    chart_sheet: bool,
    prioritize_titles: bool,
) -> impl Iterator<Item = PrintGroup> {
    let context = (i32::from(chart_sheet) * crate::ui_abi::PRINT_RIBBON_CHART)
        | (i32::from(prioritize_titles) * crate::ui_abi::PRINT_RIBBON_TITLES);
    let plan = UI.with_borrow_mut(|ui| {
        ui.print
            .call(
                &mut ui.store,
                (document_kind_code(kind), partial_breaks.into(), context),
            )
            .expect("build Page Layout ribbon in Wasm")
    });
    (0..(plan >> 60)).map(move |index| PrintGroup::from_code((plan >> (4 * index)) & 0xf))
}

pub(super) fn ribbon_file(kind: Kind, entering_save_path: bool) -> impl Iterator<Item = FileGroup> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.file
            .call(
                &mut ui.store,
                (document_kind_code(kind), i32::from(entering_save_path)),
            )
            .expect("build File ribbon in Wasm")
    });
    ordered_codes(plan).map(FileGroup::from_code)
}

pub(super) fn ribbon_file_commands(
    kind: Kind,
    group: FileGroup,
) -> impl Iterator<Item = FileCommand> {
    let plan = UI.with_borrow_mut(|ui| {
        ui.file_commands
            .call(&mut ui.store, (document_kind_code(kind), group as i32))
            .expect("build File ribbon commands in Wasm")
    });
    plan.to_le_bytes().into_iter().take_while(|&id| id != 0)
        .map(|id| FileCommand::from_code(id.into()))
}

pub(super) fn file_path_submit(saving: bool) -> FileCommand {
    UI.with_borrow_mut(|ui| {
        FileCommand::from_code(
            ui.file_path_submit
                .call(&mut ui.store, saving.into())
                .expect("resolve file path submission in Wasm") as u64,
        )
    })
}

pub(super) fn ribbon_file_activate(kind: Kind, command: FileCommand) -> Option<FileCommand> {
    let code = UI.with_borrow_mut(|ui| {
        ui.file_activate
            .call(&mut ui.store, (document_kind_code(kind), command as i32))
            .expect("activate File ribbon command in Wasm")
    });
    (code != 0).then(|| FileCommand::from_code(code as u64))
}

pub(super) fn ribbon_collapsed(current: bool, toggle: bool) -> bool {
    UI.with_borrow_mut(|ui| {
        ui.collapsed
            .call(&mut ui.store, (current.into(), toggle.into()))
            .expect("update ribbon mode in Wasm")
            != 0
    })
}

pub(super) fn ribbon_tab_actions(name: &str, kind: Kind, changed: bool, editor: bool) -> u32 {
    let tab = ribbon_tab_index(name).map_or(-1, |index| index as i32);
    UI.with_borrow_mut(|ui| {
        ui.tab_actions
            .call(
                &mut ui.store,
                (tab, document_kind_code(kind), changed.into(), editor.into()),
            )
            .expect("select ribbon tab actions in Wasm")
    })
}

pub(super) fn ribbon_regions(
    preview: bool,
    collapsed: bool,
    kind: Kind,
    width: f32,
    multiple_documents: bool,
) -> (u8, [u8; 3]) {
    let [flags, first, second, third] = UI.with_borrow_mut(|ui| {
        ui.ribbon_regions
            .call(
                &mut ui.store,
                (
                    preview.into(),
                    collapsed.into(),
                    document_kind_code(kind),
                    width,
                    multiple_documents.into(),
                ),
            )
            .expect("read ribbon regions in Wasm")
            .to_le_bytes()
    });
    (flags, [first, second, third])
}

pub(super) fn ribbon_header(
    preview: bool,
    slides: bool,
    collapsed: bool,
    multiple_documents: bool,
    read_only: bool,
    page: usize,
    pages: usize,
) -> impl Iterator<Item = (HeaderItem, bool)> {
    let mode = if preview {
        1
    } else if slides {
        2
    } else {
        0
    };
    let flags = (i32::from(collapsed) * crate::ui_abi::HEADER_COLLAPSED)
        | (i32::from(multiple_documents) * crate::ui_abi::HEADER_MULTIPLE_DOCUMENTS)
        | (i32::from(read_only) * crate::ui_abi::HEADER_READ_ONLY);
    let plan = UI.with_borrow_mut(|ui| {
        ui.header
            .call(
                &mut ui.store,
                (
                    mode,
                    flags,
                    page.min(i32::MAX as usize) as i32,
                    pages.min(i32::MAX as usize) as i32,
                ),
            )
            .expect("build ribbon header in Wasm")
    });
    use crate::ui_abi::{HEADER_ITEM_BITS, HEADER_ITEM_CAPACITY};
    (0..HEADER_ITEM_CAPACITY)
        .map(move |index| (plan >> (index * HEADER_ITEM_BITS)) & ((1 << HEADER_ITEM_BITS) - 1))
        .take_while(|code| *code != 0)
        .map(move |code| {
            let item = HeaderItem::from_code(code);
            let enabled = match item {
                HeaderItem::PreviousPage => plan & PREVIOUS_ENABLED != 0,
                HeaderItem::NextPage => plan & NEXT_ENABLED != 0,
                HeaderItem::Save | HeaderItem::Undo | HeaderItem::Redo => {
                    plan & crate::ui_abi::HEADER_WRITES_ENABLED != 0
                }
                _ => true,
            };
            (item, enabled)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_preview_gates_output_range_controls() {
        assert_eq!(preview_output_state(0, true), [false; 3]);
        assert_eq!(preview_output_state(1, false), [true, false, false]);
        assert_eq!(preview_output_state(1, true), [true; 3]);
        assert_eq!(preview_output_state(3, false), [true, true, false]);
        assert_eq!(preview_output_state(3, true), [true; 3]);
    }

    #[test]
    fn bundled_guest_builds_compact_dimension_commands() {
        let groups = dimension_groups();
        assert!(groups.iter().flatten().copied().eq(DimensionCommand::ALL));
        assert_eq!(
            dimension_button(DimensionCommand::ToggleRows).label,
            "行を折りたたむ／展開"
        );
        for item in DimensionCommand::ALL {
            let button = dimension_button(item);
            assert!(!button.label.is_empty());
            assert!(!button.icon.is_empty());
            assert_eq!(
                (button.height, button.icon_size, button.text_size),
                (
                    52,
                    f32::from(crate::ui_abi::RIBBON_COMMAND_ICON_SIZE),
                    f32::from(crate::ui_abi::RIBBON_COMMAND_TEXT_SIZE)
                )
            );
        }
        assert_eq!(dimension_enabled(false, [7, 0, 1], [2, 0, 1]), 0);
        let mask = dimension_enabled(true, [7, 1, 2], [0, 0, 0]);
        let enabled = |item: DimensionCommand| mask & (1 << item as u8) != 0;
        assert!(!enabled(DimensionCommand::GroupRows));
        assert!(enabled(DimensionCommand::UngroupRows));
        assert!(enabled(DimensionCommand::ToggleRows));
        assert!(enabled(DimensionCommand::GroupColumns));
        assert!(!enabled(DimensionCommand::UngroupColumns));
        assert!(!enabled(DimensionCommand::ToggleColumns));
    }

    #[test]
    fn bundled_guest_routes_file_path_submission() {
        for kind in [Kind::Spreadsheet, Kind::Document, Kind::Presentation] {
            assert_eq!(
                ribbon_file_activate(kind, file_path_submit(false)),
                Some(FileCommand::OpenPath)
            );
            assert_eq!(
                ribbon_file_activate(kind, file_path_submit(true)),
                Some(FileCommand::Save)
            );
        }
    }

    #[test]
    fn bundled_guest_controls_chart_trendline_fields() {
        use crate::ui_abi::{TRENDLINE_CUSTOM_DASH, TRENDLINE_EDITABLE, TRENDLINE_SELECTED};
        use TrendlineControl::*;

        assert_eq!(chart_trendline_controls(0, TRENDLINE_SELECTED), 0);
        assert_eq!(chart_trendline_controls(6, TRENDLINE_EDITABLE), 0);
        let base = chart_trendline_controls(0, TRENDLINE_EDITABLE);
        assert_eq!(
            base & (Group.bit() | Intercept.bit() | Forward.bit()),
            Group.bit() | Intercept.bit() | Forward.bit()
        );
        assert_eq!(
            base & (Order.bit() | Period.bit() | Remove.bit() | CustomDash.bit()),
            0
        );
        let polynomial = chart_trendline_controls(4, TRENDLINE_EDITABLE | TRENDLINE_SELECTED);
        assert_ne!(polynomial & Remove.bit(), 0);
        assert_ne!(polynomial & Order.bit(), 0);
        assert_eq!(
            polynomial & (Equation.bit() | RSquared.bit()),
            Equation.bit() | RSquared.bit()
        );
        let average = chart_trendline_controls(5, TRENDLINE_EDITABLE | TRENDLINE_CUSTOM_DASH);
        assert_ne!(average & Period.bit(), 0);
        assert_ne!(average & CustomDash.bit(), 0);
        assert_eq!(
            average
                & (Forward.bit()
                    | Backward.bit()
                    | Intercept.bit()
                    | Order.bit()
                    | Equation.bit()
                    | RSquared.bit()),
            0
        );
        assert_eq!(chart_trendline_spec(Period).label, "期間");
        assert_eq!(chart_trendline_spec(Curve).width, 128);
    }

    #[test]
    fn bundled_guest_defines_spreadsheet_ruby_formatting_choices() {
        use crate::ui_abi::{
            SHEET_RUBY_EDITABLE, SHEET_RUBY_FORMATTING, SHEET_RUBY_HAS_RANGE_READINGS,
            SHEET_RUBY_HAS_READING, SHEET_RUBY_MULTIPLE_READINGS, SHEET_RUBY_TEXT_CELL,
        };
        use SheetRubyControl::*;
        let fields = [
            Alignment,
            TextKind,
            Size,
            Font,
            Color,
            Emphasis,
            ResetFormat,
        ];
        for (state, expected) in [
            (0, false),
            (SHEET_RUBY_EDITABLE, false),
            (SHEET_RUBY_HAS_READING, false),
            (SHEET_RUBY_EDITABLE | SHEET_RUBY_HAS_READING, true),
        ] {
            let actual = sheet_ruby_controls(state | SHEET_RUBY_FORMATTING)
                .map(|(item, enabled)| (item as u8, enabled))
                .collect::<Vec<_>>();
            assert_eq!(actual, fields.map(|item| (item as u8, expected)));
            let first =
                sheet_ruby_controls(state | SHEET_RUBY_FORMATTING | SHEET_RUBY_MULTIPLE_READINGS)
                    .next();
            let expected_first = if state & SHEET_RUBY_HAS_READING != 0 {
                (ChooseReading, true)
            } else {
                (Alignment, false)
            };
            assert_eq!(
                first.map(|(item, enabled)| (item as u8, enabled)),
                Some((expected_first.0 as u8, expected_first.1))
            );
        }
        assert_eq!(sheet_ruby_field(ChooseReading).label, "既存の読み");
        assert_eq!(
            sheet_ruby_controls(SHEET_RUBY_EDITABLE | SHEET_RUBY_FORMATTING | SHEET_RUBY_TEXT_CELL)
                .filter(|(_, enabled)| *enabled)
                .map(|(item, _)| item as u8)
                .collect::<Vec<_>>(),
            [
                Alignment as u8,
                TextKind as u8,
                Size as u8,
                Font as u8,
                Color as u8,
                Emphasis as u8,
            ]
        );
        assert_eq!(sheet_ruby_field(ChooseReading).text_size, 15.);
        let preview = sheet_ruby_preview();
        assert_eq!(
            (preview.width, preview.height, preview.text_size),
            (142, 48, 15.)
        );
        assert_eq!(preview.missing_cell, "文字のセルを選択");
        assert_eq!(sheet_ruby_field(TextKind).width, 172);
        let range_only =
            SHEET_RUBY_EDITABLE | SHEET_RUBY_FORMATTING | SHEET_RUBY_HAS_RANGE_READINGS;
        assert_eq!(
            sheet_ruby_controls(range_only)
                .filter(|(_, enabled)| *enabled)
                .map(|(item, _)| item as u8)
                .collect::<Vec<_>>(),
            [
                Alignment as u8,
                TextKind as u8,
                Size as u8,
                Font as u8,
                Color as u8,
                Emphasis as u8,
                ResetFormat as u8,
            ],
        );
        assert_eq!(
            sheet_ruby_options(Alignment),
            ["既定", "左寄せ", "中央揃え", "均等割り付け"]
        );
        assert_eq!(
            sheet_ruby_options(TextKind),
            ["変換なし", "ひらがな", "全角カタカナ", "半角カタカナ"]
        );
    }

    #[test]
    fn bundled_guest_orders_and_gates_chart_print_sizes() {
        use PrintButton::{ChartActualSize, ChartFillPage, ChartProportional};
        let states = |current, editable| {
            chart_print_size_controls(current, editable)
                .map(|(item, enabled, selected)| (item as u8, enabled, selected))
                .collect::<Vec<_>>()
        };
        assert!(states(None, true).is_empty());
        for editable in [false, true] {
            assert_eq!(
                states(Some(ChartActualSize), editable),
                [
                    (ChartFillPage as u8, editable, false),
                    (ChartProportional as u8, editable, false),
                    (ChartActualSize as u8, editable, true),
                ]
            );
        }
    }

    #[test]
    fn bundled_guest_defines_print_feed_choices() {
        use crate::ui_abi::FilePrintLabel::*;
        for (item, label) in [
            (Resolution, "印刷解像度 DPI"),
            (AutomaticResolution, "自動"),
            (Feed, "給紙・両面"),
            (CustomTray, "トレイ {id}"),
        ] {
            assert_eq!(file_print_label(item), label);
        }
        let options = |field| {
            print_feed_options(field)
                .iter()
                .map(|(code, label)| (*code, label.as_str()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            options(PrintField::PaperSource),
            [
                (0, "既定のトレイ"),
                (1, "上段"),
                (2, "下段"),
                (3, "中段"),
                (4, "手差し"),
                (5, "封筒"),
                (6, "封筒手差し"),
                (7, "自動給紙"),
                (8, "連続用紙"),
                (9, "小型用紙"),
                (10, "大型用紙"),
                (11, "大容量"),
                (14, "カセット"),
            ]
        );
        assert_eq!(
            options(PrintField::Duplex),
            [(0, "既定の印刷面"), (1, "片面"), (2, "長辺とじ"), (3, "短辺とじ")]
        );
    }

    #[test]
    fn bundled_guest_defines_print_error_and_note_options() {
        use crate::ui_abi::{PrintItem, PrintItemChoice::*};
        let (errors, error_choices) = print_item(PrintItem::Errors);
        assert_eq!((&*errors.label, errors.width), ("エラー", 112));
        assert_eq!(errors.text_size, 15.);
        assert!(error_choices.iter().map(|(id, label)| (*id, label.as_str())).eq([
            (ErrorDisplayed, "そのまま"),
            (ErrorBlank, "空欄"),
            (ErrorDash, "--"),
            (ErrorNotAvailable, "#N/A"),
        ]));
        let (notes, note_choices) = print_item(PrintItem::Notes);
        assert_eq!((&*notes.label, notes.width), ("注釈", 145));
        assert_eq!(notes.text_size, 15.);
        assert!(note_choices.iter().map(|(id, label)| (*id, label.as_str())).eq([
            (NoteNone, "印刷しない"),
            (NoteAsDisplayed, "画面どおり"),
            (NoteAtEnd, "シートの末尾"),
        ]));
    }

    #[test]
    fn bundled_guest_selects_ruby_neighbors_across_batches() {
        use crate::ui_abi::RUBY_POSITION_BATCH;
        let candidates = || {
            [(4, 2), (1, 1)]
                .into_iter()
                .chain((5..5 + RUBY_POSITION_BATCH as u32).map(|row| (row, 1)))
                .chain([(3, 4), (3, 2), (3, 3)])
        };
        assert_eq!(ruby_neighbor(candidates(), (3, 3), true), Some((3, 4)));
        assert_eq!(
            ruby_neighbor_with(
                candidates().map(|(row, column)| ((row, column), (row + 10, column + 20))),
                (3, 3),
                true,
            ),
            Some((13, 24))
        );
        assert_eq!(ruby_neighbor(candidates(), (3, 3), false), Some((3, 2)));
        assert_eq!(ruby_neighbor(candidates(), (1, 1), false), None);
        assert_eq!(ruby_neighbor(std::iter::empty(), (3, 3), true), None);
    }

    #[test]
    fn bundled_guest_gates_home_spreadsheet_ruby_controls() {
        use crate::ui_abi::{
            SHEET_RUBY_CHART_SHEET, SHEET_RUBY_EDITABLE, SHEET_RUBY_HAS_RANGE_READINGS,
            SHEET_RUBY_HOME, SHEET_RUBY_MIXED_VISIBILITY, SheetRubyControl::*,
        };
        let controls = |state| sheet_ruby_controls(SHEET_RUBY_HOME | state).collect::<Vec<_>>();
        let readings = SHEET_RUBY_HAS_RANGE_READINGS;
        assert!(matches!(controls(readings).as_slice(),
            [(HomeEdit, true), (HomeShow, false), (Size, false), (HomeAutoFit, false)]));
        assert!(matches!(controls(SHEET_RUBY_EDITABLE).as_slice(),
            [(HomeEdit, true), (HomeShow, false), (Size, false), (HomeAutoFit, true)]));
        assert!(matches!(controls(SHEET_RUBY_EDITABLE | readings | SHEET_RUBY_MIXED_VISIBILITY).as_slice(),
            [(HomeEdit, true), (HomeMixed, true), (Size, true), (HomeAutoFit, true)]));
        assert!(controls(SHEET_RUBY_EDITABLE | readings | SHEET_RUBY_CHART_SHEET)
            .iter().all(|(_, enabled)| !enabled));
        assert_eq!(sheet_ruby_field(HomeEdit).label, "読みを編集");
        assert_eq!(sheet_ruby_field(HomeAutoFit).label, "行高調整");
    }

    #[test]
    fn bundled_guest_gates_spreadsheet_ruby_by_selection_draft_and_read_only_state() {
        use crate::ui_abi::{
            SHEET_RUBY_CAN_MOVE_NEXT, SHEET_RUBY_CAN_MOVE_PREVIOUS, SHEET_RUBY_EDITABLE,
            SHEET_RUBY_HAS_DRAFT, SHEET_RUBY_HAS_RANGE_READINGS, SHEET_RUBY_HAS_READING,
            SHEET_RUBY_NAVIGATION, SHEET_RUBY_TEXT_CELL,
        };
        use SheetRubyControl::*;
        let controls = |state| {
            sheet_ruby_controls(state)
                .chain(sheet_ruby_controls(state | SHEET_RUBY_NAVIGATION))
                .filter(|(_, enabled)| *enabled)
                .map(|(item, _)| item as u8)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            controls(
                SHEET_RUBY_TEXT_CELL
                    | SHEET_RUBY_HAS_READING
                    | SHEET_RUBY_HAS_RANGE_READINGS
                    | SHEET_RUBY_CAN_MOVE_PREVIOUS
                    | SHEET_RUBY_CAN_MOVE_NEXT
            ),
            [PreviousCell, NextCell].map(|item| item as u8)
        );
        assert_eq!(
            controls(SHEET_RUBY_EDITABLE | SHEET_RUBY_TEXT_CELL),
            [Base, Occurrence, Reading].map(|item| item as u8)
        );
        assert_eq!(
            controls(
                SHEET_RUBY_EDITABLE | SHEET_RUBY_HAS_RANGE_READINGS | SHEET_RUBY_CAN_MOVE_NEXT
            ),
            [Show, NextCell].map(|item| item as u8)
        );
        assert_eq!(
            controls(
                SHEET_RUBY_EDITABLE
                    | SHEET_RUBY_CAN_MOVE_PREVIOUS
                    | SHEET_RUBY_CAN_MOVE_NEXT
                    | SHEET_RUBY_TEXT_CELL
                    | SHEET_RUBY_HAS_DRAFT
                    | SHEET_RUBY_HAS_READING
            ),
            [
                Base,
                Occurrence,
                Reading,
                Apply,
                Remove,
                SetDefault,
                PreviousCell,
                NextCell,
            ]
            .map(|item| item as u8)
        );
        assert_eq!(sheet_ruby_field(Reading).label, "読み仮名");
        assert!(sheet_ruby_field(Reading).hint.contains("Enter"));
        assert!(!sheet_ruby_button(Show).icon.is_empty());
        assert_eq!(sheet_ruby_emphasis_labels()[3], "二重下線");
    }

    #[test]
    fn bundled_guest_projects_ruby_controls_for_selection_and_read_only() {
        use crate::ui_abi::{
            RUBY_APPLY, RUBY_EDIT_BASE, RUBY_EDIT_READING, RUBY_NEXT, RUBY_PREVIOUS,
        };

        assert_eq!(ruby_controls(false, true, true, true, true, true), 0);
        assert_eq!(ruby_controls(true, false, false, true, false, false), 0);
        assert_eq!(
            ruby_controls(true, false, false, false, true, false),
            RUBY_PREVIOUS
        );
        assert_eq!(
            ruby_controls(true, false, false, false, false, true),
            RUBY_NEXT
        );
        assert_eq!(
            ruby_controls(true, true, false, false, false, false),
            RUBY_EDIT_READING
        );
        assert_eq!(word_ruby_field(WordRubyControl::Reading, false).width, 132);
        assert_eq!(word_ruby_field(WordRubyControl::Reading, true).width, 124);
        use WordRubyControl::{AlignCenter, AlignDistributeLetter, AlignRightVertical};
        let supported = (1 << AlignRightVertical as u32)
            | (1 << AlignCenter as u32)
            | (1 << AlignDistributeLetter as u32);
        assert_eq!(
            word_ruby_alignments(supported)
                .map(|item| item as u8)
                .collect::<Vec<_>>(),
            [AlignCenter, AlignDistributeLetter, AlignRightVertical].map(|item| item as u8)
        );
        assert!(word_ruby_alignments(0).next().is_none());
        assert_eq!(
            word_ruby_button(WordRubyControl::Apply, true).label,
            "ルビ適用"
        );
        assert!(
            !word_ruby_field(WordRubyControl::Remove, false)
                .hint
                .is_empty()
        );
        assert_eq!(
            ruby_controls(true, true, false, true, false, false),
            RUBY_EDIT_READING | RUBY_APPLY
        );
        assert_eq!(
            ruby_controls(true, false, true, false, false, false),
            RUBY_EDIT_READING | RUBY_EDIT_BASE
        );
        assert_eq!(
            ruby_controls(true, false, true, true, true, true),
            RUBY_EDIT_READING | RUBY_EDIT_BASE | RUBY_APPLY | RUBY_PREVIOUS | RUBY_NEXT
        );
    }

    #[test]
    fn bundled_guest_has_no_host_imports() {
        let module = Module::new(
            &Engine::default(),
            include_bytes!(concat!(env!("OUT_DIR"), "/wxele-ui.wasm")),
        )
        .unwrap();
        assert_eq!(module.imports().count(), 0);
    }

    #[test]
    fn bundled_guest_clamps_preview_pages_and_preserves_aspect_ratio() {
        assert_eq!(preview_page(0, 0, 1), 0);
        assert_eq!(preview_page(0, 3, -1), 0);
        assert_eq!(preview_page(0, 3, 1), 1);
        assert_eq!(preview_page(2, 3, 1), 2);
        assert_eq!(preview_size([600., 800.], [500., 1000.], 0), [480., 640.]);
        assert_eq!(preview_size([600., 800.], [1000., 416.], 0), [300., 400.]);
        assert_eq!(preview_size([800., 400.], [10., 10.], 0), [10., 5.]);
        assert_eq!(preview_size([600., 300.], [300., 150.], 100), [800., 400.]);
        assert_eq!(preview_size([300., 600.], [300., 150.], 150), [600., 1200.]);
        assert_eq!(preview_size([0., 600.], [300., 150.], 100), [0., 0.]);
        let width = crate::ui_abi::PREVIEW_FIT_WIDTH;
        assert_eq!(
            preview_size([600., 800.], [500., 100.], width),
            [480., 640.]
        );
        assert_eq!(
            preview_size([800., 400.], [500., 100.], width),
            [480., 240.]
        );
    }

    #[test]
    fn bundled_guest_defines_preview_toolbar_controls() {
        use crate::ui_abi::{PREVIEW_FIT_PAGE, PREVIEW_FIT_WIDTH};
        assert!(!preview_toolbar(Kind::Spreadsheet, 1).show_locations);
        assert!(preview_toolbar(Kind::Spreadsheet, 2).show_locations);
        assert!(preview_toolbar(Kind::Document, 1).show_locations);
        assert!(!preview_toolbar(Kind::Presentation, 0).show_locations);
        let toolbar = preview_toolbar(Kind::Presentation, 1);
        assert!(toolbar.show_locations);
        assert_eq!(
            (
                toolbar.page_width,
                toolbar.zoom_width,
                toolbar.location_limit
            ),
            (72, 124, 420)
        );
        assert_eq!((toolbar.text_size, toolbar.counter_size), (16, 14));
        assert_eq!(
            preview_label(Kind::Presentation, PreviewLabel::Location),
            "スライドへ移動"
        );
        assert_eq!(
            preview_label(Kind::Document, PreviewLabel::Location),
            "見出しへ移動"
        );
        assert_eq!(
            preview_label(Kind::Spreadsheet, PreviewLabel::Location),
            "シートへ移動"
        );
        assert_eq!(
            preview_label(Kind::Spreadsheet, PreviewLabel::OutputPages),
            "出力ページ"
        );
        assert_eq!(
            preview_zoom_options(),
            [
                PREVIEW_FIT_PAGE,
                PREVIEW_FIT_WIDTH,
                50,
                75,
                100,
                125,
                150,
                200,
                300
            ]
        );
    }

    #[test]
    fn bundled_guest_lays_out_preview_scrolling_and_background() {
        use crate::ui_abi::{PREVIEW_FIT_PAGE, PREVIEW_FIT_WIDTH};
        let fit = preview_layout([600., 800.], [500., 416.], PREVIEW_FIT_PAGE);
        assert_eq!(fit.page, [300., 400.]);
        assert_eq!(fit.content, [500., 416.]);
        assert_eq!(fit.scroll, PreviewScroll::None);
        assert_eq!(fit.background, [224, 229, 235, 255]);
        assert_eq!(fit.raster_scale, 1.25);
        let width = preview_layout([600., 800.], [500., 416.], PREVIEW_FIT_WIDTH);
        assert_eq!(width.page, [480., 640.]);
        assert_eq!(width.content, [500., 656.]);
        assert_eq!(width.scroll, PreviewScroll::Vertical);
        let landscape = preview_layout([800., 600.], [500., 416.], PREVIEW_FIT_WIDTH);
        assert_eq!(landscape.scroll, PreviewScroll::None);
        assert_eq!(landscape.content, [500., 416.]);
        let zoom = preview_layout([600., 800.], [500., 416.], 150);
        assert_eq!(zoom.page, [1200., 1600.]);
        assert_eq!(zoom.content, [1220., 1616.]);
        assert_eq!(zoom.scroll, PreviewScroll::Both);
        assert_eq!(zoom.raster_scale, 2.);
        let horizontal = preview_layout([600., 800.], [500., 1700.], 150);
        assert_eq!(horizontal.content, [1220., 1700.]);
        assert_eq!(horizontal.scroll, PreviewScroll::Horizontal);
        let vertical = preview_layout([600., 800.], [1300., 500.], 150);
        assert_eq!(vertical.content, [1300., 1616.]);
        assert_eq!(vertical.scroll, PreviewScroll::Vertical);
        assert_eq!(
            preview_layout([600., 800.], [500., 416.], 110).raster_scale,
            1.5
        );
        assert_eq!(
            preview_layout([4000., 8000.], [500., 416.], 200).raster_scale,
            4096. / 8000.
        );
        assert_eq!(
            preview_layout([0., 800.], [500., 416.], 200).raster_scale,
            0.
        );
        let hidden = preview_layout([600., 800.], [f32::INFINITY, -1.], PREVIEW_FIT_PAGE);
        assert_eq!(hidden.page, [0., 0.]);
        assert_eq!(hidden.content, [0., 0.]);
        for page in [
            [1800.3, 8192.1],
            [8192.1, 1800.3],
            [f32::MAX, f32::MIN_POSITIVE],
        ] {
            let layout = preview_layout(page, [500., 416.], 200);
            assert!(layout.page.into_iter().all(f32::is_finite));
            assert!(
                page.into_iter()
                    .all(|edge| (edge * layout.raster_scale).ceil() <= 4096.)
            );
        }
    }

    #[test]
    fn chart_sheet_hit_testing_matches_the_fitted_chart_bounds() {
        let viewport = iced::Size::new(500., 416.);
        let chart = [600., 800.];
        let layout = chart_sheet_layout(chart, viewport, None).unwrap();
        assert_eq!(
            layout.rect,
            iced::Rectangle::new(iced::Point::new(100., 8.), iced::Size::new(300., 400.))
        );
        assert!(!layout.hit);
        for (point, hit) in [
            ([100., 8.], true),
            ([399., 407.], true),
            ([400., 8.], false),
            ([100., 408.], false),
            ([99., 8.], false),
        ] {
            let picked =
                chart_sheet_layout(chart, viewport, Some(iced::Point::new(point[0], point[1])))
                    .unwrap();
            assert_eq!(picked.rect, layout.rect);
            assert_eq!(picked.hit, hit);
        }
        assert!(chart_sheet_layout(chart, iced::Size::new(0., 416.), None).is_none());
        let large = chart_sheet_layout(chart, iced::Size::new(5000., 5000.), None).unwrap();
        assert_eq!(large.rect.height * large.density, 2048.);
    }

    #[test]
    fn bundled_guest_accepts_ascii_and_full_width_page_numbers() {
        for text in ["3", " 3 ", "　３　", "０3", "＋３", "+3"] {
            assert_eq!(preview_page_from_text(text, 3), Some(3), "{text}");
        }
        assert_eq!(preview_page_from_text("１２3", 130), Some(123));
        for text in ["", "＋", "０", "４", "-1", "１–３", "１ ２", "３😀", "三"] {
            assert_eq!(preview_page_from_text(text, 3), None, "{text}");
        }
        assert_eq!(preview_page_from_text("1", 0), None);
        assert_eq!(
            preview_page_from_text("18446744073709551616", usize::MAX),
            None
        );
        assert_eq!(preview_page_from_text(&"１".repeat(129), usize::MAX), None);
    }

    #[test]
    fn bundled_guest_resolves_shortcuts_without_intercepting_text() {
        use crate::ui_abi::{KEY_DELETE, KEY_F1};
        use Shortcut::*;
        assert_eq!(
            keyboard_shortcut(KEY_DELETE, false, false, false),
            ClearCellContents
        );
        assert_eq!(keyboard_shortcut(KEY_DELETE, false, false, true), None);
        assert_eq!(keyboard_shortcut(KEY_F1, true, false, false), ToggleRibbon);
        assert_eq!(keyboard_shortcut(KEY_F1, false, true, false), None);
        assert_eq!(
            keyboard_shortcut('`'.into(), true, false, false),
            ToggleFormulas
        );
        assert_eq!(
            keyboard_shortcut('`'.into(), true, true, true),
            ToggleFormulas
        );
        assert_eq!(keyboard_shortcut('`'.into(), false, true, false), None);
        let f5 = crate::ui_abi::KEY_F5;
        assert_eq!(keyboard_shortcut(f5, false, false, false), None);
        assert_eq!(keyboard_shortcut(f5, false, false, true), RefreshPivot);
        assert_eq!(keyboard_shortcut(f5, true, true, true), RefreshAllPivots);
        assert_eq!(keyboard_shortcut(f5, false, true, true), RefreshAllPivots);
        for (key, shift, expected) in [
            ('9', false, HideRows),
            ('9', true, ShowRows),
            ('0', false, HideColumns),
            ('0', true, ShowColumns),
            ('1', false, FormatCells),
            ('1', true, FormatGrouped),
            ('2', true, FormatTime),
            ('3', true, FormatDate),
            ('4', true, FormatYen),
            ('5', true, FormatPercent),
            ('6', true, FormatScientific),
            ('7', true, OutlineCells),
            ('&', true, OutlineCells),
            ('-', true, ClearCellBorders),
            ('_', true, ClearCellBorders),
            ('s', false, Save),
            ('s', true, SaveAs),
            ('o', false, Open),
            ('n', false, NewDocumentTab),
            ('w', false, CloseDocumentTab),
            ('n', true, None),
            ('w', true, None),
            ('z', false, Undo),
            ('z', true, Redo),
            ('y', false, Redo),
            ('p', false, Preview),
            ('f', false, Find),
            ('h', false, Find),
            ('d', false, FillDown),
            ('r', false, FillRight),
            (';', false, InsertToday),
            (';', true, InsertCurrentTime),
            (':', false, InsertCurrentTime),
            ('d', true, None),
            ('r', true, None),
            ('x', false, CutCells),
            ('a', false, SelectRegion),
            ('b', false, CellBold),
            ('i', false, CellItalic),
            ('u', false, CellUnderline),
            ('v', true, PasteValues),
            ('b', true, None),
            ('c', false, CopyCells),
            ('v', false, PasteCells),
        ] {
            assert_eq!(keyboard_shortcut(key.into(), false, true, shift), expected);
            assert_eq!(keyboard_shortcut(key.into(), false, false, shift), None);
        }
        for shift in [true, false] {
            let tab = crate::ui_abi::KEY_TAB;
            assert_eq!(keyboard_shortcut(tab, true, false, shift), CycleDocumentTab);
            assert_eq!(keyboard_shortcut(tab, true, true, shift), CycleDocumentTab);
            assert_eq!(keyboard_shortcut(tab, false, false, shift), CommitCellAcross);
            assert_eq!(keyboard_shortcut(tab, false, true, shift), None);
        }
        for key in ['あ', '越', '한', '🦀'] {
            assert_eq!(keyboard_shortcut(key.into(), false, true, false), None);
        }
    }

    #[test]
    fn chart_and_picture_placement_mirrors_and_scrolls_with_the_grid() {
        let bounds = [110., 64., 30., 15.];
        let left = grid_drawing_rect(bounds, [80., 40.], [50., 30.], 500., false);
        let right = grid_drawing_rect(bounds, [80., 40.], [50., 30.], 500., true);
        for (actual, expected) in [left.x, left.y, left.width, left.height]
            .into_iter()
            .zip([90., 62., 40., 20.])
        {
            assert!((actual - expected).abs() < 0.001);
        }
        assert_eq!(right, iced::Rectangle { x: 370., ..left });
    }

    #[test]
    fn grid_break_boundary_keeps_the_nearest_candidate_across_batches() {
        let mut axis = vec![(1, 39., 1.); GRID_AXIS_CAPACITY + 2];
        axis[0] = (2, 36., 2.);
        axis[GRID_AXIS_CAPACITY] = (5, 40., 2.);
        axis[GRID_AXIS_CAPACITY + 1] = (8, 39., 1.);
        assert_eq!(
            grid_break_boundary(&axis, true, 40., 30.0..=50.0, 5),
            Some((1, 38.))
        );
        assert_eq!(
            grid_break_boundary(&axis, true, 40., 30.0..=50.0, 8),
            Some((7, 40.))
        );
        assert_eq!(grid_break_boundary(&axis, false, 40., 41.0..=50.0, 8), None);
    }

    #[test]
    fn bundled_guest_handles_grid_drag_lifecycle_and_wheel_units() {
        use GridPointerAction as A;
        use GridPointerEvent as E;
        use GridTarget as T;
        assert_eq!(grid_pointer(E::Press, T::Cell, false, false, true, true), (A::AppendFormulaCell, true));
        assert_eq!(grid_pointer(E::Press, T::Cell, false, true, true, true), (A::ShiftSelectCell, true));
        assert_eq!(grid_pointer(E::Press, T::Cell, false, false, false, true), (A::AddSelection, true));
        let ordinary_pointer = |event, target, dragging| {
            grid_pointer(event, target, dragging, false, false, false)
        };
        let (action, dragging) = ordinary_pointer(E::Press, T::Drawing, false);
        assert_eq!((action, dragging), (A::SelectDrawing, false));
        let (action, dragging) = ordinary_pointer(E::Press, T::Cell, dragging);
        assert_eq!((action, dragging), (A::SelectCell, true));
        let (action, dragging) = ordinary_pointer(E::Move, T::None, dragging);
        assert_eq!((action, dragging), (A::None, true));
        let (action, dragging) = ordinary_pointer(E::Move, T::Cell, dragging);
        assert_eq!((action, dragging), (A::ExtendSelection, true));
        let (action, dragging) = ordinary_pointer(E::Release, T::None, dragging);
        assert_eq!((action, dragging), (A::FinishSelection, false));
        assert_eq!(
            ordinary_pointer(E::Release, T::None, dragging),
            (A::None, false)
        );
        assert_eq!(ordinary_pointer(E::Move, T::Cell, dragging), (A::None, false));
        assert_eq!(
            grid_pointer(E::Press, T::Cell, false, false, true, false),
            (A::SelectFormulaCell, true)
        );
        for formula in [false, true] {
            assert_eq!(
                grid_pointer(E::Press, T::Cell, false, true, formula, false),
                (A::ShiftSelectCell, true)
            );
        }
        assert_eq!(
            grid_pointer(E::Release, T::Cell, true, false, true, false),
            (A::FinishSelection, false)
        );
        for (target, action) in [
            (T::Outline, A::ToggleOutline),
            (T::PreviewPage, A::SelectPreviewPage),
            (T::PageBreak, A::BeginPageBreakDrag),
        ] {
            assert_eq!(ordinary_pointer(E::Press, target, true), (action, false));
            assert_eq!(ordinary_pointer(E::Move, target, true), (A::None, true));
        }
        use iced::mouse::ScrollDelta::{Lines, Pixels};
        let mut remainder = GridWheelState::default();
        assert_eq!(
            grid_wheel_axes(
                Pixels { x: 4., y: -4. },
                &mut remainder,
                GridWheelMode::Scroll,
                false
            ),
            [0, 0]
        );
        assert_eq!(
            grid_wheel_axes(
                Pixels { x: -2., y: 2. },
                &mut remainder,
                GridWheelMode::Scroll,
                false
            ),
            [0, 0]
        );
        assert_eq!(
            grid_wheel_axes(
                Pixels { x: 9., y: -9. },
                &mut remainder,
                GridWheelMode::Scroll,
                false
            ),
            [0, 1]
        );
        assert_eq!(remainder.remainder, [11., -1.]);
        assert_eq!(
            grid_wheel_axes(
                Pixels { x: 21., y: 11. },
                &mut remainder,
                GridWheelMode::Scroll,
                false
            ),
            [-1, -1]
        );
        assert_eq!(remainder.remainder, [0.; 2]);
        let _ = grid_wheel_axes(
            Pixels { x: 4., y: -4. },
            &mut remainder,
            GridWheelMode::Scroll,
            false,
        );
        assert_eq!(
            grid_wheel_axes(
                Lines { x: 1., y: 2. },
                &mut remainder,
                GridWheelMode::Horizontal,
                true
            ),
            [6, 0]
        );
        assert_eq!(remainder.remainder, [0.; 2]);
        for expected in [0, 0, 0, 1] {
            assert_eq!(
                grid_wheel_axes(
                    Lines { x: 0., y: -0.1 },
                    &mut remainder,
                    GridWheelMode::Scroll,
                    false
                ),
                [0, expected]
            );
        }
        assert_eq!(remainder.remainder, [0., -2.]);
        assert_eq!(
            grid_wheel_axes(
                Pixels { x: 0., y: -8. },
                &mut remainder,
                GridWheelMode::Scroll,
                false
            ),
            [0, 0]
        );
        assert_eq!(remainder.remainder, [0., -8.]);
        assert_eq!(grid_drag_edge(95., 0., 100., false).1, 1);
        assert_eq!(grid_drag_edge(5., 0., 100., true).1, 1);
        assert_eq!(grid_drag_edge(5., 0., 100., false), (5., -1));
        assert_eq!(grid_drag_edge(95., 0., 100., true), (95., -1));
        assert_eq!(grid_drag_edge(0.5, 0., 4., false).1, -1);
        assert_eq!(grid_drag_edge(90., 0., 100., false).1, 0);
        assert_eq!(grid_drag_edge(10., 0., 100., true).1, 0);
        assert_eq!(grid_drag_edge(2., 0., 4., false).1, 0);
        assert_eq!(grid_break_drag_scroll(95., 91., 0., 100., false), 0);
        assert_eq!(grid_break_drag_scroll(95., 90., 0., 100., false), 1);
        assert_eq!(grid_break_drag_scroll(5., 10., 0., 100., true), 1);
        assert!(!grid_break_drag_target_allowed(95., 91., &(0. ..=100.), false));
        assert!(grid_break_drag_target_allowed(95., 95., &(0. ..=100.), true));
        assert!(grid_break_drag_target_allowed(100., 95., &(0. ..=100.), false));
        assert!(!grid_break_drag_target_allowed(101., 95., &(0. ..=100.), true));
        use crate::ui_abi::{
            GRID_BREAK_MOVE_PARTIAL, GRID_BREAK_MOVE_WHOLE, GRID_BREAK_PIN_PARTIAL,
            GRID_BREAK_PIN_WHOLE,
        };
        assert_eq!(grid_break_drop(4, None, true, true, true), 0);
        assert_eq!(grid_break_drop(4, Some(4), true, true, true), 0);
        assert_eq!(
            grid_break_drop(4, Some(6), true, true, true),
            GRID_BREAK_PIN_PARTIAL
        );
        assert_eq!(
            grid_break_drop(4, Some(6), true, true, false),
            GRID_BREAK_PIN_WHOLE
        );
        assert_eq!(
            grid_break_drop(4, Some(6), false, true, false),
            GRID_BREAK_MOVE_PARTIAL
        );
        assert_eq!(
            grid_break_drop(4, Some(6), false, false, false),
            GRID_BREAK_MOVE_WHOLE
        );
        assert_eq!(
            grid_drag_edge(250., 20., 100., false),
            (100_f32.next_down(), 4)
        );
        assert_eq!(grid_drag_edge(-30., 20., 100., true), (20., 2));
        assert_eq!(grid_drag_edge(50., 20., 100., false), (50., 0));
        assert_eq!(grid_drag_edge(50., 20., 20., false), (20., 0));
        assert_eq!(sheet_scroll_thumb(25, 100, 200., false), (44.5, 22.));
        assert_eq!(sheet_scroll_thumb(25, 100, 200., true), (133.5, 22.));
        assert_eq!(sheet_scroll_seek(54.5, 10., 178., 100, false), 25);
        assert_eq!(sheet_scroll_seek(143.5, 10., 178., 100, true), 25);
        assert_eq!(sheet_scroll_seek(10.5, 10., 0.5, 100, false), 100);
        assert_eq!(sheet_scroll_seek(10.5, 10., 0.5, 100, true), 0);
        for (event, action) in [
            (E::Move, A::UpdatePageBreakDrag),
            (E::Release, A::FinishPageBreakDrag),
            (E::Cancel, A::CancelPageBreakDrag),
            (E::Other, A::CapturePageBreakDrag),
            (E::Press, A::CapturePageBreakDrag),
        ] {
            assert_eq!(
                grid_pointer(event, T::ActivePageBreak, false, false, false, false),
                (action, false)
            );
        }
    }

    #[test]
    fn bundled_guest_projects_grid_axes_across_chunks_and_skips_hidden_cells() {
        let entries = (1..=130).map(|id| (id, if id == 64 { 0. } else { 3. }));
        let positions = grid_axis(entries, 0., 197., 197., true);
        assert_eq!(positions.len(), 66);
        assert_eq!(positions[0], (1, 194., 3.));
        assert_eq!(positions[62], (63, 8., 3.));
        assert_eq!(positions[63], (65, 5., 3.));
        assert_eq!(positions[65], (67, -1., 3.));
        let rows = grid_axis(
            [(12, 8.), (13, 0.), (14, 4.)].into_iter(),
            20.,
            29.,
            0.,
            false,
        );
        assert_eq!(rows, [(12, 20., 8.), (14, 28., 4.)]);
    }

    #[test]
    fn bundled_guest_resolves_grid_hits_at_boundaries_in_both_directions() {
        let entries = || (1..=130).map(|id| (id, if id == 64 { 0. } else { 3. }));
        for (pointer, id) in [(188.999, 63), (189., 65), (192., 66)] {
            assert_eq!(
                grid_axis_hit(entries(), 0., 197., 0., false, pointer),
                Some(id)
            );
        }
        for (pointer, id) in [(7.999, 65), (8., 63), (11., 62)] {
            assert_eq!(
                grid_axis_hit(entries(), 0., 197., 197., true, pointer),
                Some(id)
            );
        }
        assert_eq!(grid_axis_hit(entries(), 0., 197., 197., true, 197.), None);
    }

    #[test]
    fn bundled_guest_selects_workspace_and_prioritizes_file_list_over_preview() {
        use WorkspacePane::*;
        for (kind, files, preview, notes, editable, expected) in [
            (Kind::Spreadsheet, false, false, false, false, Spreadsheet),
            (Kind::Document, false, false, false, false, Word),
            (Kind::Presentation, false, false, false, true, Slides),
            (Kind::Presentation, false, false, true, true, SlideNotes),
            (
                Kind::Presentation,
                false,
                false,
                true,
                false,
                ReadOnlySlideNotes,
            ),
            (Kind::Presentation, false, true, true, true, PrintPreview),
            (Kind::Spreadsheet, true, true, false, false, Files),
        ] {
            let plan = workspace_layout(kind, files, preview, notes, editable, false);
            assert_eq!(plan.pane, expected);
            assert_eq!(
                (
                    plan.status_height,
                    plan.status_text_size,
                    plan.status_padding
                ),
                (18, 10, 5)
            );
        }
    }

    #[test]
    fn bundled_guest_projects_home_font_and_alignment_commands() {
        use HomeFormat::*;
        use HomeFormatGroup::{Font, Horizontal, Script, TextFit, Vertical};
        assert_eq!(
            ribbon_home_formats(Kind::Spreadsheet, Font).collect::<Vec<_>>(),
            [Bold, Italic, Underline, Strike, TextColor, Fill, Borders]
        );
        assert_eq!(
            ribbon_home_formats(Kind::Spreadsheet, HomeFormatGroup::SingleRowFont)
                .collect::<Vec<_>>(),
            [Bold, Italic, Underline, TextColor, Fill, Borders]
        );
        assert_eq!(
            ribbon_home_formats(Kind::Document, Font).collect::<Vec<_>>(),
            [
                Bold,
                Italic,
                Underline,
                Strike,
                Superscript,
                Subscript,
                Baseline
            ]
        );
        assert_eq!(
            ribbon_home_formats(Kind::Spreadsheet, Horizontal).collect::<Vec<_>>(),
            [AlignLeft, AlignCenter, AlignRight]
        );
        assert_eq!(
            ribbon_home_formats(Kind::Spreadsheet, Vertical).collect::<Vec<_>>(),
            [AlignTop, AlignMiddle, AlignBottom],
        );
        assert_eq!(
            ribbon_home_formats(Kind::Spreadsheet, TextFit).collect::<Vec<_>>(),
            [Wrap, Shrink],
        );
        assert_eq!(
            ribbon_home_formats(Kind::Spreadsheet, Script).collect::<Vec<_>>(),
            [Superscript, Subscript, Baseline],
        );
        for (kind, group) in [
            (Kind::Document, Script),
            (Kind::Presentation, Script),
            (Kind::Document, Horizontal),
            (Kind::Document, Vertical),
            (Kind::Document, TextFit),
            (Kind::Presentation, Horizontal),
            (Kind::Presentation, Vertical),
            (Kind::Presentation, Font),
            (Kind::Presentation, TextFit),
        ] {
            assert_eq!(ribbon_home_formats(kind, group).next(), None);
        }
        assert_eq!(home_format_button(TextColor).label, "文字色");
        assert_eq!(home_format_button(Borders).label, "罫線");
        assert_eq!(home_format_button(AlignCenter).label, "中央");
        assert_eq!(home_format_button(AlignMiddle).label, "上下中央");
        assert_eq!(home_format_button(Wrap).label, "折り返し");
        assert_eq!(home_format_button(Shrink).label, "縮小表示");
        for item in HomeFormat::ALL {
            let button = home_format_button(item);
            assert!(!button.label.is_empty() && button.text_size < button.icon_size);
            assert!(
                button
                    .icon
                    .iter()
                    .all(|[opcode, ..]| (1..=9).contains(opcode))
            );
        }
        assert_eq!(home_format_button(AlignCenter).height, 58);
        assert_eq!(home_format_button(MergeCells).height, 60);
        assert_ne!(
            home_format_button(AlignLeft).icon,
            home_format_button(AlignRight).icon
        );
        assert_eq!(home_format_button(Bold).icon, [[9, 5, 0, b'B', 1]]);
    }

    #[test]
    fn bundled_guest_projects_word_decoration_controls() {
        use WordDecoration::*;
        let expected = [
            DoubleStrike,
            ClearDoubleStrike,
            Highlight,
            UnderlineStyle,
            UnderlineColor,
            Position,
            CharacterSpacing,
            HorizontalInVertical,
            ClearHorizontalInVertical,
        ];
        for (selected, read_only, expected_enabled) in [
            (true, false, true),
            (false, false, false),
            (true, true, false),
        ] {
            let (enabled, items) = ribbon_word_decorations(Kind::Document, selected, read_only);
            assert_eq!(enabled, expected_enabled);
            assert_eq!(items.collect::<Vec<_>>(), expected);
        }
        for kind in [Kind::Spreadsheet, Kind::Presentation] {
            let (enabled, mut items) = ribbon_word_decorations(kind, true, false);
            assert!(!enabled);
            assert_eq!(items.next(), None);
        }
        let group = word_decoration_control(Group);
        assert_eq!(group.label, "文字の装飾");
        assert_eq!(
            (group.height, group.text_size, group.column_gap),
            (crate::ui_abi::HOME_GROUP_HEIGHT, 13, 3)
        );
        let strike = word_decoration_control(DoubleStrike);
        let clear_strike = word_decoration_control(ClearDoubleStrike);
        assert_eq!(&strike.icon[..9], &clear_strike.icon[..9]);
        assert_eq!(&strike.icon[9..], &[[1, 3, 11, 23, 11], [1, 3, 16, 23, 16]]);
        assert_eq!(
            &clear_strike.icon[9..],
            &[[1, 18, 3, 24, 9], [1, 24, 3, 18, 9]]
        );
        assert_eq!(
            (
                strike.width,
                strike.height,
                strike.icon_size,
                strike.text_size
            ),
            (87, 60, 24, 15)
        );
        let underline_control = word_decoration_control(UnderlineColor);
        assert!(underline_control.icon.is_empty());
        assert_eq!(underline_control.label, "下線色");
        assert_eq!(
            (
                underline_control.width,
                underline_control.text_size,
                underline_control.padding
            ),
            (68, 13, [1, 3])
        );
        assert!(
            word_decoration_control(PositionHint)
                .label
                .contains("Enter")
        );
        let highlight = word_decoration_options(Highlight);
        assert_eq!(
            highlight
                .iter()
                .map(|option| option.label.as_str())
                .collect::<Vec<_>>(),
            ["なし", "黄", "緑", "水色", "赤", "紫", "青"]
        );
        assert!(matches!(
            highlight[0].format(),
            crate::formats::word_headers::Format::Highlight("none")
        ));
        assert!(matches!(
            highlight[3].format(),
            crate::formats::word_headers::Format::Highlight("cyan")
        ));
        let underline = word_decoration_options(UnderlineColor);
        assert_eq!(underline.len(), 5);
        assert!(matches!(
            underline[0].format(),
            crate::formats::word_headers::Format::VisibleUnderlineColor([0, 0, 0])
        ));
        assert!(matches!(
            underline[2].format(),
            crate::formats::word_headers::Format::VisibleUnderlineColor([190, 25, 40])
        ));
        let styles = word_decoration_options(UnderlineStyle);
        assert_eq!(word_decoration_control(UnderlineStyle).label, "下線の線種");
        assert_eq!(styles.len(), 18);
        assert_eq!(styles[17].label, "二重波線");
        assert!(matches!(
            styles[17].format(),
            crate::formats::word_headers::Format::UnderlineStyle(style) if style == "wavyDouble"
        ));
        assert!(word_decoration_options(Position).is_empty());
    }

    #[test]
    fn bundled_guest_disables_only_paste_for_read_only_documents() {
        let commands = |read_only| {
            clipboard_commands(Kind::Document, read_only, true, false)
                .map(|(item, enabled)| {
                    let (button, _) = clipboard_button(item);
                    assert!(!button.icon.is_empty());
                    assert_eq!((button.height, button.text_size), (60, 15.));
                    (button.label.as_str(), enabled)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            commands(false),
            [("貼り付け", true), ("コピー", true), ("切り取り", true)]
        );
        assert_eq!(
            commands(true),
            [("貼り付け", false), ("コピー", true), ("切り取り", false)]
        );
        assert_eq!(clipboard_commands(Kind::Presentation, false, false, false).count(), 2);
    }

    #[test]
    fn wasm_allows_external_values_but_limits_styles_to_copied_cells() {
        for kind in [Kind::Spreadsheet, Kind::Document, Kind::Presentation] {
            for read_only in [false, true] {
                for copied in [false, true] {
                    let partial = clipboard_commands(kind, read_only, copied, copied)
                        .filter(|(item, _)| matches!(item, ClipboardButton::PasteStyles | ClipboardButton::PasteValues | ClipboardButton::PasteTransposed | ClipboardButton::PasteFormulas))
                        .collect::<Vec<_>>();
                    if kind == Kind::Spreadsheet {
                        assert_eq!(partial.len(), 4);
                        assert_eq!(partial[3].1, !read_only && copied);
                        assert_eq!(partial[2].1, !read_only);
                        assert_eq!(partial[0].1, !read_only && copied);
                        assert_eq!(partial[1].1, !read_only);
                        for ((item, _), width) in partial.into_iter().zip([72, 57, 72, 72]) {
                            let (button, help) = clipboard_button(item);
                            assert_eq!((button.width, button.height, button.text_size), (width, 60, 15.));
                            assert!(!help.is_empty() && !button.icon.is_empty());
                        }
                    } else {
                        assert!(partial.is_empty());
                    }
                }
            }
        }
    }

    #[test]
    fn bundled_guest_describes_data_buttons_and_disables_read_only_sort() {
        for read_only in [false, true] {
            let buttons: Vec<_> = data_controls(read_only, false, DataSection::SortAndFilter)
                .take(5)
                .map(|(item, enabled)| {
                    let label = match item {
                        DataControl::Ascending | DataControl::Descending => {
                            let spec = data_button(item);
                            assert!(!spec.icon.is_empty());
                            &spec.label
                        }
                        _ => &data_field(item).label,
                    };
                    (label.as_str(), enabled)
                })
                .collect();
            assert_eq!(
                buttons,
                [
                    ("昇順", !read_only),
                    ("降順", !read_only),
                    ("キー列（例 A,-B）", !read_only),
                    ("先頭行は見出し", !read_only),
                    ("読み順", !read_only)
                ]
            );
        }
    }

    #[test]
    fn bundled_guest_describes_filter_in_both_states_even_in_read_only_mode() {
        for (active, status, command) in [(false, "すべての行", "適用"), (true, "適用中", "解除")]
        {
            let controls: Vec<_> = data_controls(true, active, DataSection::SortAndFilter)
                .skip(5)
                .map(|(item, enabled)| {
                    let label = match item {
                        DataControl::ApplyFilter | DataControl::ClearFilter => {
                            &data_button(item).label
                        }
                        _ => &data_field(item).label,
                    };
                    (label.as_str(), enabled)
                })
                .collect();
            assert_eq!(
                controls,
                [("行の絞り込み", true), (status, false), (command, true)]
            );
        }
    }

    #[test]
    fn bundled_guest_name_manager_gates_mutations_and_defines_compact_controls() {
        use crate::ui_abi::{
            NAMES_CONTEXT, NAMES_EDITABLE, NAMES_OPEN, NAMES_SELECTED, NAMES_VALID, NameControl::*,
        };
        assert_eq!(name_control_state(Open, 0), 3);
        assert_eq!(name_control_state(Apply, 0), 0);
        let context = NAMES_OPEN | NAMES_CONTEXT;
        assert_eq!(name_control_state(Choice, context), 3);
        assert_eq!(name_control_state(Apply, context | NAMES_VALID), 1);
        assert_eq!(name_control_state(Remove, context | NAMES_SELECTED), 1);
        assert_eq!(
            name_control_state(Apply, context | NAMES_EDITABLE | NAMES_VALID),
            3
        );
        assert_eq!(
            name_control_state(Remove, context | NAMES_EDITABLE | NAMES_SELECTED),
            3
        );
        assert_eq!(
            name_control_state(Scope, context | NAMES_EDITABLE | NAMES_SELECTED),
            1
        );
        assert_eq!(name_control_state(Scope, context | NAMES_EDITABLE), 3);
        assert_eq!(
            name_control_state(Apply, NAMES_OPEN | NAMES_EDITABLE | NAMES_VALID),
            1
        );
        assert_eq!(name_button(Open).label, "名前の管理");
        assert_eq!(name_field(Formula).width, 250);
        assert_eq!(name_field(Choice).text_size, 14.);
        assert!(!name_button(Remove).icon.is_empty());
    }

    #[test]
    fn data_pages_keep_every_available_command_group_once_at_both_widths() {
        use crate::ui_abi::{DATA_PAGE_NARROW, DATA_PAGE_SHIFT, DataGroup::*, DataPage};
        for narrow in [0, DATA_PAGE_NARROW] {
            let available = (1 << DataGroup::ALL.len()) - 1;
            let mut seen = 0;
            for page in [DataPage::Edit, DataPage::Summary, DataPage::Sheet, DataPage::Pivot, DataPage::Validation] {
                let mask = available | narrow | ((page as u32) << DATA_PAGE_SHIFT);
                let groups = data_group_plan(mask).map(|(group, _)| group).collect::<Vec<_>>();
                match page {
                    DataPage::Edit if narrow == 0 => assert_eq!(groups, [Names, Table, Sort, Filter, Cleanup]),
                    DataPage::Edit => assert_eq!(groups, [Sort, Filter, Cleanup]),
                    DataPage::Summary => assert_eq!(groups, [Summary]),
                    DataPage::Sheet if narrow == 0 => assert_eq!(groups, [Sheet]),
                    DataPage::Sheet => assert_eq!(groups, [Names, Table, Sheet]),
                    DataPage::Validation => assert_eq!(groups, [Validation]),
                    DataPage::Pivot => assert!(groups.contains(&SelectedPivot)),
                }
                for group in groups {
                    let bit = 1 << group as u32;
                    assert_eq!(seen & bit, 0);
                    seen |= bit;
                }
            }
            assert_eq!(seen, available);
        }
    }

    #[test]
    fn bundled_guest_orders_and_names_available_data_groups() {
        let plan = |mask| {
            data_group_plan(mask)
                .map(|(group, divider)| (data_group_label(group), divider))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            plan((1 << DataGroup::ALL.len()) - 1),
            [
                ("ピボットの印刷", true),
                ("名前", false),
                ("テーブル", false),
                ("シートのピボットテーブル", true),
                ("ピボット設定", false),
                ("エラー表示", false),
                ("空白表示", false),
                ("値フィールド", false),
                ("ピボットキャッシュ（ブック全体）", true),
                ("並べ替え", true),
                ("フィルター", true),
                ("データ整理", true),
                ("集計", true),
                ("シート", false),
                ("入力規則", false),
            ]
        );
        assert_eq!(
            plan((1 << DataGroup::Summary as u8) | (1 << DataGroup::Sheet as u8)),
            [("集計", true), ("シート", false)]
        );
        assert!(plan(0).is_empty());
    }

    #[test]
    fn bundled_guest_requires_an_editable_xlsx_and_multiple_rows_for_table_resize() {
        use crate::ui_abi::{DATA_TABLE_HAS_PACKAGE as PACKAGE, DATA_TABLE_HAS_ROWS as ROWS};
        assert!(
            data_controls(false, ROWS, DataSection::Table)
                .next()
                .is_none()
        );
        assert!(
            data_controls(true, PACKAGE | ROWS, DataSection::Table)
                .next()
                .is_none()
        );
        assert!(matches!(
            data_controls(false, PACKAGE, DataSection::Table).next(),
            Some((DataControl::ResizeTable, false))
        ));
        assert!(matches!(
            data_controls(false, PACKAGE | ROWS, DataSection::Table).next(),
            Some((DataControl::ResizeTable, true))
        ));
    }

    #[test]
    fn bundled_guest_describes_pivot_name_and_caption_editors() {
        use DataControl::*;
        let plan = |read_only, draft, section| {
            data_controls(read_only, draft, section)
                .map(|(item, enabled)| (item as u8, enabled))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            plan(false, false, DataSection::PivotIdentity),
            [
                (PivotName as u8, true),
                (ApplyPivotName as u8, false),
                (PivotStyle as u8, true),
            ]
        );
        assert_eq!(
            plan(false, true, DataSection::PivotIdentity),
            [
                (PivotName as u8, true),
                (ApplyPivotName as u8, true),
                (PivotStyle as u8, true),
            ]
        );
        for read_only in [false, true] {
            assert_eq!(
                plan(read_only, false, DataSection::PivotPrint),
                [
                    (PivotPrintTitles as u8, !read_only),
                    (PivotPrintItems as u8, !read_only),
                    (PivotItemPageBreak as u8, !read_only),
                    (PreviewPivot as u8, true),
                ]
            );
        }
        for (section, field, label) in [
            (
                DataSection::PivotErrorCaption,
                PivotErrorCaption,
                "空欄で非表示",
            ),
            (
                DataSection::PivotMissingCaption,
                PivotMissingCaption,
                "空白セルの表示文字列",
            ),
        ] {
            assert_eq!(
                plan(true, false, section),
                [
                    (field as u8, false),
                    (ApplyPivotCaption as u8, false),
                    (ResetPivotCaption as u8, false)
                ]
            );
            assert_eq!(data_field(field).label, label);
        }
    }

    #[test]
    fn bundled_guest_preserves_pivot_lookup_when_editing_is_unavailable() {
        use crate::ui_abi::{
            DATA_CACHE_CAN_SCHEDULE, DATA_PIVOT_CAN_REFRESH, DATA_PIVOT_DETAIL_CELL,
            DATA_PIVOT_HAS_SOURCE, DATA_PIVOT_SCHEDULED,
        };
        use DataControl::*;
        let state = DATA_PIVOT_CAN_REFRESH | DATA_PIVOT_HAS_SOURCE | DATA_PIVOT_SCHEDULED;
        let controls = |read_only, flags, section| {
            data_controls(read_only, flags, section)
                .map(|(item, enabled)| (item as u8, enabled))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            controls(true, state | DATA_PIVOT_DETAIL_CELL, DataSection::SelectedPivot),
            [
                (PivotTableChoice as u8, true),
                (PivotRefresh as u8, false),
                (PivotSource as u8, true),
                (PivotDetails as u8, false),
                (PivotUnschedule as u8, false)
            ]
        );
        assert!(controls(false, state, DataSection::SelectedPivot)
            .contains(&(PivotDetails as u8, false)));
        assert!(controls(false, state | DATA_PIVOT_DETAIL_CELL, DataSection::SelectedPivot)
            .contains(&(PivotDetails as u8, true)));
        assert_eq!(
            controls(false, DATA_CACHE_CAN_SCHEDULE, DataSection::PivotCaches),
            [
                (CacheCompare as u8, true),
                (CacheRefresh as u8, true),
                (CacheSchedule as u8, true),
                (CacheUnschedule as u8, false)
            ]
        );
        assert!(
            controls(
                false,
                state | crate::ui_abi::DATA_PIVOT_EDIT_SOURCE,
                DataSection::SelectedPivot
            )
            .ends_with(&[
                (PivotSourceRange as u8, true),
                (ApplyPivotSourceRange as u8, true),
                (ResetPivotSourceRange as u8, false),
            ])
        );
        assert_eq!(
            controls(
                false,
                state
                    | crate::ui_abi::DATA_PIVOT_EDIT_SOURCE
                    | crate::ui_abi::DATA_PIVOT_SOURCE_DRAFT,
                DataSection::SelectedPivot,
            )
            .last(),
            Some(&(ResetPivotSourceRange as u8, true))
        );
    }

    #[test]
    fn bundled_guest_defines_the_existing_pivot_value_editors() {
        use DataControl::*;
        for (item, label, width, size, padding) in [
            (PivotValueFormatHeading, "値の表示形式", 0, 10.0, 0),
            (PivotValueFormatPreset, "ユーザー定義", 135, 11.0, 3),
            (PivotValueFormatCode, "書式コード", 135, 11.0, 3),
        ] {
            let field = data_field(item);
            assert_eq!(
                (field.label.as_str(), field.width, field.text_size, field.padding),
                (label, width, size, padding)
            );
        }
        for read_only in [true, false] {
            let fields: Vec<_> = data_controls(read_only, false, DataSection::PivotValues)
                .map(|(item, enabled)| {
                    let field = data_field(item);
                    (item as u8, field.label.as_str(), field.width, enabled)
                })
                .collect();
            assert_eq!(
                fields,
                [
                    (PivotValueField as u8, "値フィールド", 135, !read_only),
                    (PivotValueAggregate as u8, "集計方法", 135, !read_only),
                    (PivotValueDisplay as u8, "表示方法", 135, !read_only)
                ]
            );
        }
    }

    #[test]
    fn bundled_guest_enables_sheet_movement_only_toward_a_visible_neighbor() {
        use crate::ui_abi::{DATA_SHEET_CAN_MOVE_LEFT as LEFT, DATA_SHEET_CAN_MOVE_RIGHT as RIGHT};
        for read_only in [false, true] {
            for state in [0, LEFT, RIGHT, LEFT | RIGHT] {
                let controls = data_controls(read_only, state, DataSection::Sheet)
                    .map(|(item, enabled)| (item as u8, enabled))
                    .collect::<Vec<_>>();
                assert_eq!(
                    controls,
                    [
                        (DataControl::SheetName as u8, !read_only),
                        (DataControl::RenameSheet as u8, !read_only),
                        (
                            DataControl::MoveSheetLeft as u8,
                            !read_only && state & LEFT != 0
                        ),
                        (
                            DataControl::MoveSheetRight as u8,
                            !read_only && state & RIGHT != 0
                        ),
                    ]
                );
            }
        }
    }

    #[test]
    fn bundled_guest_describes_pivot_fields_and_switches_wrap_direction() {
        use DataControl::*;
        let fields = data_controls(false, false, DataSection::PivotFields)
            .map(|(item, enabled)| (item as u8, enabled))
            .collect::<Vec<_>>();
        assert_eq!(
            fields,
            [
                PivotRows,
                PivotValues,
                PivotColumns,
                PivotAggregate,
                PivotDisplay
            ]
            .map(|item| (item as u8, true))
        );
        for (across, label) in [(false, "列あたりの件数"), (true, "行あたりの件数")] {
            let filters =
                data_controls(true, across, DataSection::PivotFilters).collect::<Vec<_>>();
            assert_eq!(filters.len(), 5);
            assert!(filters.iter().all(|(_, enabled)| !enabled));
            assert_eq!(data_field(filters[3].0).label, label);
        }
    }

    #[test]
    fn bundled_guest_disables_summary_and_pivot_creation_in_read_only_mode() {
        for read_only in [false, true] {
            use DataControl::*;
            let controls: Vec<_> = data_controls(read_only, false, DataSection::Summary)
                .map(|(item, enabled)| (item as u8, enabled))
                .collect();
            assert_eq!(
                controls,
                [
                    (SummaryRange as u8, !read_only),
                    (SummaryDetails as u8, !read_only),
                    (Summarize as u8, !read_only),
                    (CreatePivot as u8, !read_only),
                    (LinkedSummary as u8, !read_only),
                    (RefreshLinkedSummary as u8, !read_only)
                ]
            );
            assert_eq!(data_button(RefreshLinkedSummary).label, "連動更新");
            assert_eq!(data_button(LinkedSummary).label, "連動合計");
            assert_eq!(data_button(CreatePivot).label, "ピボット作成");
            assert_eq!(data_field(SummaryRange).width, 112);
        }
    }

    #[test]
    fn bundled_guest_keeps_search_available_for_read_only_documents() {
        let controls = |kind, has_query, read_only| {
            search_controls(kind, has_query, read_only)
                .map(|(item, enabled)| (item as u8, enabled))
                .collect::<Vec<_>>()
        };
        use SearchControl::*;
        assert_eq!(
            controls(Kind::Document, true, true),
            [
                (Query as u8, true),
                (FindNext as u8, true),
                (Replacement as u8, false),
                (ReplaceSelection as u8, false),
                (ReplaceAll as u8, false),
                (WordControls as u8, true),
                (WordWidth as u8, true),
            ]
        );
        assert_eq!(
            controls(Kind::Spreadsheet, false, false),
            [
                (Query as u8, true),
                (FindNext as u8, false),
                (Replacement as u8, true),
                (ReplaceArea as u8, false),
                (ReplaceSheet as u8, false),
                (ReplaceBook as u8, false),
                (WholeCell as u8, true),
                (SkipFormulas as u8, true),
                (BookSearch as u8, true),
                (SheetWidth as u8, true),
                (VisibleCells as u8, true),
                (IgnoreCase as u8, true),
                (Wildcards as u8, true),
            ]
        );
        assert_eq!(search_button(ReplaceAll).label, "全置換");
        assert!(!search_button(FindNext).icon.is_empty());
        assert!(search_field(FindNext).hint.contains("Shift+F3"));
        assert_eq!(search_field(Query).label, "検索する文字列");
        assert_eq!(search_field(Replacement).padding, [5, 7]);
        assert_eq!(search_field(Query).text_size, 14.);
        assert_eq!(search_field(WordControls).height, 17.);
        assert!(search_field(WordControls).hint.contains(r"\n 段落内改行"));
    }

    #[test]
    fn wasm_view_groups_keep_the_ruby_editor_first_and_sheet_specific() {
        use ViewGroup::*;
        use crate::ui_abi::view_flags::{CHART_SHEET, RUBY_EDITOR_OPEN};
        let shell = [Scale, Workspace, DocumentFonts, Window];
        let sheet = [WorkbookHeadings, ColumnDirection, DisplayItems, Objects, Gridlines, SheetVisibility];
        let groups = |kind, flags| view_groups(kind, flags).collect::<Vec<_>>();
        assert_eq!(groups(Kind::Document, RUBY_EDITOR_OPEN),
            [Scale, WordOutline, Workspace, DocumentFonts, Window]);
        assert_eq!(groups(Kind::Presentation, 0), shell);
        assert_eq!(
            groups(Kind::Spreadsheet, CHART_SHEET | RUBY_EDITOR_OPEN),
            [shell.as_slice(), &sheet].concat()
        );
        assert_eq!(
            groups(Kind::Spreadsheet, 0),
            [&[Scale, RubyButton, SheetProtection][..], &shell[1..], &sheet].concat()
        );
        assert_eq!(
            groups(Kind::Spreadsheet, RUBY_EDITOR_OPEN),
            [&[RubyEditor, Scale, SheetProtection][..], &shell[1..], &sheet].concat()
        );
    }

    #[test]
    fn bundled_guest_supplies_view_commands_for_each_workspace() {
        use crate::ui_abi::view_flags::*;
        let labels = |kind, flags| {
            view_commands(kind, flags, (0, 0))
                .map(|(item, _, _)| {
                    let button = view_button(item);
                    assert_eq!(button.height, 60);
                    assert!(!button.icon.is_empty());
                    button.label.as_str()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(Kind::Spreadsheet, 0),
            [
                "印刷プレビュー",
                "印刷ガイド",
                "自動改ページ線",
                "リボン最小化",
                "行・列を固定",
                "先頭行を固定",
                "先頭列を固定",
                "固定解除"
            ]
        );
        assert_eq!(
            labels(Kind::Document, PREVIEW),
            ["編集画面", "リボン最小化"]
        );
        assert_eq!(
            labels(Kind::Presentation, 0),
            [
                "印刷プレビュー",
                "リボン最小化",
                "スライド表示",
                "発表者ノート"
            ]
        );
        assert_eq!(
            labels(Kind::Presentation, WINDOW),
            ["文書を閉じる", "ファイルを開く"]
        );
    }

    #[test]
    fn bundled_guest_supplies_view_command_states() {
        use crate::ui_abi::{ViewButton::*, view_flags::*};
        let panes = |flags, frozen| {
            view_commands(Kind::Spreadsheet, flags, frozen)
                .skip(4)
                .map(|(item, enabled, selected)| (item as u8, enabled, selected))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            panes(CAN_CHANGE_PANES, (0, 0)),
            [
                (FreezePanes as u8, false, false),
                (FreezeTopRow as u8, true, false),
                (FreezeFirstColumn as u8, true, false),
                (UnfreezePanes as u8, false, false),
            ]
        );
        assert_eq!(
            panes(CAN_CHANGE_PANES | SELECTION_AFTER_A1, (1, 0)),
            [
                (FreezePanes as u8, true, false),
                (FreezeTopRow as u8, true, true),
                (FreezeFirstColumn as u8, true, false),
                (UnfreezePanes as u8, true, false),
            ]
        );
        assert_eq!(
            panes(SELECTION_AFTER_A1, (0, 1))[2],
            (FreezeFirstColumn as u8, false, true)
        );
        assert_eq!(
            panes(SELECTION_AFTER_A1, (2, 3))[0],
            (FreezePanes as u8, false, true)
        );
        assert!(matches!(
            view_commands(Kind::Presentation, NOTES_VISIBLE, (0, 0)).last(),
            Some((SlideNotes, true, true))
        ));
        assert!(
            view_commands(Kind::Presentation, SLIDE_CANVAS_VISIBLE, (0, 0))
                .any(|state| matches!(state, (SlideCanvas, true, true)))
        );
        assert_eq!(
            workspace_layout(Kind::Presentation, false, false, false, false, true).pane,
            WorkspacePane::SlideCanvas
        );
        let print = |flags| {
            view_commands(Kind::Spreadsheet, flags, (0, 0))
                .skip(1)
                .take(2)
        };
        let flags = PRINT_GUIDES_VISIBLE | AUTO_PAGE_BREAKS_VISIBLE;
        assert!(matches!(
            print(flags).next(),
            Some((PrintGuides, true, true))
        ));
        assert!(matches!(
            print(flags).last(),
            Some((AutoPageBreaks, false, true))
        ));
        assert!(matches!(
            print(CAN_CHANGE_AUTO_PAGE_BREAKS).last(),
            Some((AutoPageBreaks, true, false))
        ));
    }

    #[test]
    fn bundled_guest_supplies_print_button_states() {
        use PrintButton::*;
        let breaks = ([Some(true), None, Some(false), Some(true)], true);
        let read_only = print_button_states(false, false, 1., true, true, breaks, true);
        for item in PrintButton::ALL {
            assert_eq!(
                read_only(item),
                (
                    matches!(item, Preview | Print | Pdf | HeaderFormat),
                    matches!(item, ActualSize | BreakBeforeRow | PartialBreakBeforeColumn),
                )
            );
        }
        let invalid_range = print_button_states(true, false, 1., false, true, breaks, true);
        assert_eq!(invalid_range(BreakBeforeRow), (true, true));
        assert_eq!(invalid_range(BreakBeforeColumn), (false, false));
        assert_eq!(invalid_range(PartialBreakBeforeRow), (true, false));
        assert_eq!(invalid_range(PartialBreakBeforeColumn), (true, true));
        assert_eq!(invalid_range(ResetBreaks), (true, false));
        assert_eq!(invalid_range(AddSelectionRange), (false, false));
        assert_eq!(invalid_range(ExcludeSelectionRange), (false, false));
        assert_eq!(invalid_range(SelectionRange), (true, false));
        assert_eq!(invalid_range(ActualSize), (true, true));
        assert_eq!(invalid_range(ClearSelectionRange), (true, false));
        assert_eq!(invalid_range(ClearUnsupportedTitles), (true, false));
        for item in [ApplyRepeatTitles, RepeatSelectedRows, RepeatSelectedColumns] {
            assert_eq!(invalid_range(item), (false, false));
        }
        let fit_pages = print_button_states(true, true, 1., true, false, ([None; 4], false), false);
        assert_eq!(fit_pages(ResetBreaks), (false, false));
        assert_eq!(fit_pages(ActualSize), (true, false));
        assert_eq!(fit_pages(AddSelectionRange), (true, false));
        assert_eq!(fit_pages(ExcludeSelectionRange), (false, false));
        assert_eq!(fit_pages(ClearSelectionRange), (false, false));
        assert_eq!(fit_pages(ApplyRepeatTitles), (true, false));
        assert_eq!(fit_pages(ClearUnsupportedTitles), (false, false));
        assert_eq!(
            print_button_states(true, false, 0.9, true, true, breaks, false)(ActualSize),
            (true, false)
        );
    }

    #[test]
    fn bundled_guest_describes_print_title_buttons() {
        use PrintButton::*;
        let rows = print_button(RepeatSelectedRows);
        let columns = print_button(RepeatSelectedColumns);
        let apply = print_button(ApplyRepeatTitles);
        let clear = print_button(ClearUnsupportedTitles);
        assert_eq!(rows.label, "選択行");
        assert_eq!(columns.label, "選択列");
        assert_eq!(apply.label, "適用");
        assert_eq!(clear.label, "未対応見出しを解除");
        assert_eq!(rows.icon, columns.icon);
        assert_ne!(clear.icon, rows.icon);
        assert_eq!(apply.icon, print_button(ApplyBreaks).icon);
    }

    #[test]
    fn bundled_guest_supplies_file_button_labels_and_dimensions() {
        let save_as = file_button(FileCommand::SaveAs);
        assert_eq!(
            (&*save_as.label, save_as.width, save_as.height),
            ("名前を付けて", 102, 52)
        );
        assert_eq!(file_button(FileCommand::HandoutPdf).label, "配布資料PDF");
        assert_ne!(
            file_button(FileCommand::HandoutPdf).icon,
            file_button(FileCommand::SlidePdf).icon,
        );
        for id in 1..=FileCommand::NewMonthlySales as u64 {
            let spec = file_button(FileCommand::from_code(id));
            assert!(
                spec.icon
                    .iter()
                    .all(|[opcode, ..]| (1..=8).contains(opcode))
            );
        }
        assert_eq!(
            file_button(FileCommand::Open).icon,
            header_button(HeaderItem::Open).icon
        );
        assert_ne!(
            file_button(FileCommand::Print).icon,
            file_button(FileCommand::Pdf).icon
        );
        for kind in [Kind::Spreadsheet, Kind::Document, Kind::Presentation] {
            for group in ribbon_file(kind, false) {
                for command in ribbon_file_commands(kind, group) {
                    let spec = file_button(command);
                    assert!(!spec.label.is_empty());
                    assert!(spec.width >= 35 && spec.text_size < spec.icon_size);
                }
            }
        }
    }

    #[test]
    fn bundled_home_number_formats_separate_labels_from_valid_saved_codes() {
        let spec = sheet_home_format_spec();
        assert_eq!(
            (spec.field.label.as_str(), spec.field.width),
            ("表示形式", 196)
        );
        assert_eq!(
            (spec.mixed.as_str(), spec.custom.as_str()),
            ("混在", "ユーザー定義")
        );
        for read_only in [false, true] {
            for chart_sheet in [false, true] {
                for has_range in [false, true] {
                    for has_format in [false, true] {
                        assert_eq!(
                            sheet_home_format_state(read_only, chart_sheet, has_range, has_format),
                            (!read_only && !chart_sheet, has_range && !has_format),
                        );
                    }
                }
            }
        }
        let formats = home_number_formats();
        let mut codes = std::collections::BTreeSet::new();
        let mut labels = std::collections::BTreeSet::new();
        for format in formats {
            assert!(!format.label.is_empty());
            assert!(labels.insert(format.label.as_str()), "{}", format.label);
            assert!(codes.insert(format.code.as_str()), "{}", format.code);
            crate::number_format::validate(&format.code)
                .unwrap_or_else(|error| panic!("{}: {error}", format.code));
        }
        assert_eq!(formats.first().unwrap().code, "General");
        assert_eq!(formats.last().unwrap().code, "@");
        for (label, input, expected) in [
            ("通貨（円）", "1234", "¥1,234"),
            ("正負ゼロ色分け", "-1234", "(1,234)"),
        ] {
            let format = formats.iter().find(|choice| choice.label == label).unwrap();
            assert_eq!(crate::model::format_number(input, &format.code), expected);
        }
    }

    #[test]
    fn bundled_sheet_dimension_controls_gate_edits_and_draft_submission() {
        let spec = sheet_dimension_spec();
        assert_eq!(spec.labels, ["行高", "列幅"]);
        assert_eq!(
            (spec.field.width, spec.label_size, spec.spacing),
            (74, 14., 5.)
        );
        assert_eq!(
            sheet_dimension_state(false, false, [true, false]),
            (true, [true, false])
        );
        assert_eq!(
            sheet_dimension_state(false, false, [false, true]),
            (true, [false, true])
        );
        assert_eq!(
            sheet_dimension_state(false, false, [false; 2]),
            (true, [false; 2])
        );
        assert_eq!(
            sheet_dimension_state(true, false, [true; 2]),
            (false, [false; 2])
        );
        assert_eq!(
            sheet_dimension_state(false, true, [true; 2]),
            (false, [false; 2])
        );
    }

    #[test]
    fn bundled_cell_layout_pickers_keep_display_angles_and_reading_order() {
        use crate::ui_abi::CellLayoutPicker::*;
        let (field, labels) = cell_layout_picker(Vertical);
        assert_eq!((field.label.as_str(), field.width), ("縦位置", 116));
        assert_eq!(
            labels,
            &["上揃え", "上下中央", "下揃え", "上下両端", "上下均等"]
        );
        let (_, labels) = cell_layout_picker(ReadingOrder);
        assert_eq!(labels, &["自動", "左から右", "右から左"]);
        let (_, labels) = cell_layout_picker(Rotation);
        assert_eq!(labels.last().unwrap(), "積み重ね");
        let (field, labels) = cell_layout_picker(Indent);
        assert_eq!(field.label, "字下げ");
        assert_eq!(
            *labels,
            (0..=15).map(|level| level.to_string()).collect::<Vec<_>>()
        );
        for (rotation, angle) in [
            (0, Some(0)),
            (90, Some(90)),
            (91, Some(-1)),
            (180, Some(-90)),
            (181, None),
            (255, None),
        ] {
            assert_eq!(cell_layout_rotation_degrees(rotation), angle);
        }
    }

    #[test]
    fn bundled_guest_projects_home_format_state_for_the_active_selection() {
        use crate::ui_abi::{
            HOME_BOLD, HOME_BOLD_MIXED, HOME_CAN_MERGE, HOME_CAN_UNMERGE, HOME_CELL_RANGE,
            HOME_CELL_SCRIPT_MIXED, HOME_CELL_SUBSCRIPT, HOME_CELL_SUPERSCRIPT, HOME_READ_ONLY,
            HOME_WORD_SELECTION, HOME_WRAP_MIXED,
        };
        use HomeFormat::*;
        let cell_state =
            |flags| home_format_states(Kind::Spreadsheet, flags, Some(AlignRight), Some(AlignTop));
        let editable = cell_state(HOME_CELL_RANGE | HOME_BOLD | HOME_WRAP_MIXED);
        assert_eq!(editable.button(Bold), (true, true, false));
        assert_eq!(
            cell_state(HOME_CELL_RANGE | HOME_BOLD_MIXED).button(Bold),
            (true, false, true)
        );
        assert_eq!(editable.button(AlignRight), (true, true, false));
        assert_eq!(editable.button(AlignLeft), (true, false, false));
        assert_eq!(editable.button(AlignTop), (true, true, false));
        assert_eq!(editable.button(Wrap), (true, false, true));
        assert_eq!(editable.button(Shrink), (true, false, false));
        for flags in [0, HOME_CELL_RANGE | HOME_READ_ONLY] {
            assert_eq!(cell_state(flags).button(Fill), (false, false, false));
            assert_eq!(cell_state(flags).button(Wrap), (false, false, false));
            assert_eq!(cell_state(flags).button(Superscript), (false, false, false));
            assert_eq!(
                cell_state(flags).button(TextColor),
                cell_state(flags).button(Fill)
            );
        }
        for (flags, selected) in [
            (0, Baseline),
            (HOME_CELL_SUPERSCRIPT, Superscript),
            (HOME_CELL_SUBSCRIPT, Subscript),
        ] {
            let state = cell_state(flags | HOME_CELL_RANGE);
            for item in [Superscript, Subscript, Baseline] {
                assert_eq!(state.button(item), (true, item == selected, false));
                assert_eq!(
                    cell_state(HOME_CELL_RANGE | HOME_CELL_SCRIPT_MIXED).button(item),
                    (true, false, true)
                );
            }
        }
        let merge = cell_state(HOME_CAN_MERGE);
        assert_eq!(merge.button(MergeCells), (true, false, false));
        assert_eq!(merge.button(UnmergeCells), (false, false, false));
        let unmerge = cell_state(HOME_CAN_UNMERGE);
        assert_eq!(unmerge.button(MergeCells), (false, false, false));
        assert_eq!(unmerge.button(UnmergeCells), (true, true, false));
        let unavailable = (false, false, false);
        assert_eq!(cell_state(0).button(MergeCells), unavailable);
        assert_eq!(
            cell_state(HOME_CAN_UNMERGE | HOME_READ_ONLY).button(UnmergeCells),
            unavailable
        );
        let word_state = |flags| home_format_states(Kind::Document, flags, None, None);
        assert_eq!(word_state(HOME_CAN_MERGE).button(MergeCells), unavailable);
        assert!(word_state(0).button(Bold).0);
        assert!(!word_state(0).button(Superscript).0);
        assert!(word_state(HOME_WORD_SELECTION).button(Superscript).0);
        assert!(
            !word_state(HOME_WORD_SELECTION | HOME_READ_ONLY)
                .button(Superscript)
                .0
        );
        assert!(!word_state(HOME_READ_ONLY).button(Bold).0);
    }

    #[test]
    fn bundled_guest_supplies_tab_labels_dimensions_and_icons() {
        let layout = ribbon_tab(6);
        assert_eq!(layout.name, "ページ レイアウト");
        assert_eq!(layout.label, "レイアウト");
        assert_eq!((layout.width, layout.height, layout.underline), (87, 52, 2));
        assert_eq!(ribbon_tab(13).name, "図形の書式");
        assert_eq!(ribbon_tab(9).width, 48);
        for index in 0..RIBBON_TAB_COUNT {
            let tab = ribbon_tab(index);
            assert!(!tab.name.is_empty() && !tab.label.is_empty());
            assert!(tab.icon.iter().all(|[opcode, ..]| (1..=8).contains(opcode)));
        }
        assert_eq!(ribbon_tab(0).icon, header_button(HeaderItem::Open).icon);
        assert_ne!(ribbon_tab(9).icon, ribbon_tab(14).icon);
    }

    #[test]
    fn bundled_guest_paints_tinted_tabs_and_ribbon_commands() {
        use iced::widget::image::Handle;
        let has_color = |handle: &Handle, expected: [u8; 4]| {
            let Handle::Rgba { pixels, .. } = handle else {
                panic!("expected guest pixels")
            };
            pixels.chunks_exact(4).any(|pixel| pixel == expected)
        };
        assert!(has_color(
            ribbon_tab_raster(1, Some(Kind::Document)),
            [35, 91, 155, 255]
        ));
        assert!(has_color(ribbon_tab_raster(1, None), [51, 65, 81, 255]));
        assert!(has_color(ribbon_tab_raster(11, None), [30, 117, 168, 255]));
        for command in [
            FileCommand::Open,
            FileCommand::Save,
            FileCommand::Print,
            FileCommand::Pdf,
        ] {
            assert!(has_color(file_button_raster(command), [51, 65, 81, 255]));
        }
        for command in [
            HomeFormat::Bold,
            HomeFormat::Italic,
            HomeFormat::Underline,
            HomeFormat::Strike,
        ] {
            assert!(has_color(
                &home_format_button(command).raster,
                [51, 65, 81, 255]
            ));
        }
        for command in [
            WordDecoration::DoubleStrike,
            WordDecoration::ClearDoubleStrike,
            WordDecoration::HorizontalInVertical,
            WordDecoration::ClearHorizontalInVertical,
        ] {
            assert!(has_color(
                word_decoration_control(command).raster.as_ref().unwrap(),
                [51, 65, 81, 255]
            ));
        }
        assert!(
            word_decoration_control(WordDecoration::Highlight)
                .raster
                .is_none()
        );
        for (code, icon) in ToolbarIcon::ALL.into_iter().enumerate() {
            assert_eq!(icon as usize, code);
            assert!(
                has_color(toolbar_icon(icon), [51, 65, 81, 255]),
                "toolbar icon {code}"
            );
        }
    }

    #[test]
    fn bundled_guest_opens_context_menu_and_commits_only_retained_edits() {
        use crate::ui_abi::{GRID_CONTEXT_COMMIT, GRID_CONTEXT_KEEP};
        let sheet = Kind::Spreadsheet;
        assert!(grid_context_open_allowed(sheet, false, false, false));
        assert!(!grid_context_open_allowed(sheet, true, false, false));
        assert!(!grid_context_open_allowed(sheet, false, true, false));
        assert!(!grid_context_open_allowed(sheet, false, false, true));
        assert!(!grid_context_open_allowed(
            Kind::Document,
            false,
            false,
            false
        ));
        let range = (1, 2, 2, 3);
        assert_eq!(
            grid_context_selection_actions(range, (2, 3), false, false),
            GRID_CONTEXT_KEEP
        );
        assert_eq!(
            grid_context_selection_actions(range, (2, 3), false, true),
            GRID_CONTEXT_KEEP | GRID_CONTEXT_COMMIT,
        );
        assert_eq!(grid_context_selection_actions(range, (2, 3), true, true), 0);
        assert_eq!(
            grid_context_selection_actions(range, (2, 4), false, true),
            0
        );
    }

    #[test]
    fn bundled_guest_positions_sheet_drop_marker_inside_tab() {
        use iced::{Point, Rectangle};
        let bounds = Rectangle { x: 40., y: 10., width: 70., height: 24. };
        let origin = Point::new(0., 20.);
        let point = Point::new(40., 20.);
        assert_eq!(sheet_tab_drop_target(0, 0, bounds, origin, point, true), Some((0., 3.)));
        assert_eq!(sheet_tab_drop_target(2, 0, bounds, origin, Point::new(75., 20.), true), Some((67., 3.)));
        assert_eq!(sheet_tab_drop_target(0, 0, bounds, point, point, true), None);
        assert_eq!(sheet_tab_drop_target(2, 0, bounds, origin, point, false), Some((0., 2.)));
        assert_eq!(sheet_tab_drop_target(0, 2, bounds, origin, point, false), Some((68., 2.)));
        assert_eq!(sheet_tab_drop_target(0, 2, Rectangle { width: 1., ..bounds }, origin, point, false), Some((0., 1.)));
        assert_eq!(sheet_tab_drop_target(0, 0, bounds, origin, point, false), None);
        assert_eq!(sheet_tab_drop_target(0, 2, bounds, Point::new(39., 20.), point, false), None);
        assert_eq!(sheet_tab_drop_target(0, 2, bounds, origin, Point::new(110., 20.), false), None);
        assert_eq!(sheet_tab_drop_target(0, 2, bounds, origin, Point::new(40., 34.), false), None);
    }

    #[test]
    fn bundled_guest_distinguishes_sheet_tab_clicks_from_drags() {
        use iced::Point;
        let origin = Point::new(20., 20.);
        assert!(!sheet_tab_drag_started(origin, origin));
        assert!(!sheet_tab_drag_started(origin, Point::new(24., 24.)));
        assert!(sheet_tab_drag_started(origin, Point::new(14., 20.)));
        assert!(sheet_tab_drag_started(origin, Point::new(24., 25.)));
    }

    #[test]
    fn bundled_guest_only_focuses_sheet_menu_name_when_editable() {
        use crate::ui_abi::{SHEET_MENU_FOCUS_NAME, SHEET_MENU_OPEN};
        assert_eq!(sheet_tab_menu_open(false, true, false), 0);
        assert_eq!(sheet_tab_menu_open(true, false, false), 0);
        assert_eq!(sheet_tab_menu_open(true, true, true), SHEET_MENU_OPEN);
        assert_eq!(
            sheet_tab_menu_open(true, true, false),
            SHEET_MENU_OPEN | SHEET_MENU_FOCUS_NAME,
        );
    }

    #[test]
    fn bundled_guest_keeps_sheet_tab_menu_above_the_status_bar() {
        use iced::{Rectangle, Size};
        let menu = Size::new(288., 194.);
        assert_eq!(
            sheet_tab_menu_bounds(Size::new(960., 600.), menu, 18),
            Rectangle {
                x: 90.,
                y: 386.,
                width: 288.,
                height: 194.
            }
        );
        assert_eq!(
            sheet_tab_menu_bounds(Size::new(200., 120.), menu, 18),
            Rectangle {
                x: 0.,
                y: 0.,
                width: 200.,
                height: 100.
            }
        );
        assert_eq!(
            sheet_tab_menu_bounds(Size::new(300., 18.), menu, 18).height,
            0.
        );
    }

    #[test]
    fn bundled_guest_preserves_sheet_menu_availability_and_dimensions() {
        use crate::ui_abi::*;
        let actions = SHEET_MENU_LEFT | SHEET_MENU_HIDE_REMOVE | SHEET_MENU_REVEAL;
        let read_only = sheet_tab_menu(actions);
        assert_eq!(read_only.enabled, 0);
        assert_eq!(
            read_only.rows,
            [
                SHEET_MENU_NAME_ROW,
                SHEET_MENU_MOVE_ROW,
                SHEET_MENU_STRUCTURE_ROW,
                0
            ]
        );
        assert_eq!((read_only.width, read_only.height), (288., 150.));
        let editable = sheet_tab_menu(SHEET_MENU_EDIT | actions);
        assert_eq!(editable.enabled, SHEET_MENU_EDIT | actions);
        assert_eq!(editable.height, 194.);
        assert_eq!(
            editable.rows,
            [
                SHEET_MENU_NAME_ROW,
                SHEET_MENU_MOVE_ROW,
                SHEET_MENU_STRUCTURE_ROW,
                SHEET_MENU_REVEAL_ROW
            ]
        );
        assert_eq!(editable.control_padding, [8, 10]);
        assert_eq!(sheet_tab_menu(SHEET_MENU_EDIT).height, 150.);
    }

    #[test]
    fn bundled_guest_orders_workspace_regions_with_optional_panels() {
        use crate::ui_abi::{CLOSE_CANCEL, CLOSE_DISCARD, CLOSE_SAVE};
        let confirmation = close_confirmation();
        assert_eq!(
            confirmation.prompt.replace("{title}", "集計😀"),
            "「集計😀」に未保存の変更があります"
        );
        assert_eq!(
            confirmation.buttons.each_ref().map(|(id, danger, label)| (
                *id,
                *danger,
                label.as_str()
            )),
            [
                (CLOSE_SAVE, false, "保存して閉じる"),
                (CLOSE_DISCARD, true, "破棄して閉じる"),
                (CLOSE_CANCEL, false, "戻る"),
            ]
        );
        use crate::ui_abi::*;
        assert!(workspace_regions(0, false, false).eq([
            WORKSPACE_REGION_RIBBON,
            WORKSPACE_REGION_CONTENT,
            WORKSPACE_REGION_STATUS,
        ]));
        assert!(
            workspace_regions(WORKSPACE_PRINT_WARNING | WORKSPACE_CELL_PALETTE, true, true).eq([
                WORKSPACE_REGION_RIBBON,
                WORKSPACE_REGION_PRINT_WARNING,
                WORKSPACE_REGION_PALETTE,
                WORKSPACE_REGION_CLOSE,
                WORKSPACE_REGION_CONTENT,
                WORKSPACE_REGION_WARNINGS,
                WORKSPACE_REGION_STATUS,
            ])
        );
    }

    #[test]
    fn bundled_guest_orders_status_items_by_workspace() {
        use crate::ui_abi::*;
        let items = |kind, files, preview| {
            workspace_layout(kind, files, preview, false, false, false).status_items
        };
        assert_eq!(
            items(Kind::Spreadsheet, false, false),
            [STATUS_SHEET, STATUS_NOTICE, STATUS_WARNINGS, 0]
        );
        assert_eq!(
            items(Kind::Document, false, false),
            [STATUS_CHARACTERS, STATUS_NOTICE, STATUS_RUBY, STATUS_WARNINGS]
        );
        assert_eq!(
            items(Kind::Spreadsheet, false, true),
            [STATUS_NOTICE, STATUS_PREVIEW, STATUS_WARNINGS, 0]
        );
        assert_eq!(
            items(Kind::Spreadsheet, true, true),
            [STATUS_NOTICE, STATUS_WARNINGS, 0, 0]
        );
        assert_eq!(
            items(Kind::Presentation, false, false),
            [STATUS_NOTICE, STATUS_WARNINGS, 0, 0]
        );
    }

    #[test]
    fn bundled_guest_selects_workspace_print_warning_and_cell_palette() {
        use crate::ui_abi::*;
        let panel = print_warning_panel();
        assert_eq!(panel.warning, "繰り返し見出しを解決できません");
        assert_eq!(panel.preview, "選択範囲をプレビュー");
        assert_eq!(panel.settings, "ページ レイアウト");
        assert_eq!(panel.background, [255, 246, 221]);
        let requested = ACCESSORY_UNRESOLVED_TITLES | ACCESSORY_PALETTE_REQUESTED;
        let sheet = Kind::Spreadsheet;
        assert_eq!(
            workspace_accessories(sheet, requested),
            WORKSPACE_PRINT_WARNING | WORKSPACE_PRINT_SETTINGS | WORKSPACE_CELL_PALETTE
        );
        for flag in [ACCESSORY_PREVIEW, ACCESSORY_READ_ONLY] {
            assert_eq!(
                workspace_accessories(sheet, requested | flag),
                WORKSPACE_PRINT_WARNING
            );
        }
        for flag in [ACCESSORY_BROWSER, ACCESSORY_CHART_SHEET] {
            assert_eq!(workspace_accessories(sheet, requested | flag), 0);
        }
        assert_eq!(workspace_accessories(Kind::Document, requested), 0);
        assert_eq!(
            workspace_accessories(sheet, requested | ACCESSORY_PAGE_LAYOUT),
            WORKSPACE_PRINT_WARNING | WORKSPACE_CELL_PALETTE
        );
    }

    #[test]
    fn bundled_guest_composes_ribbon_regions_for_editing_and_print_preview() {
        use crate::ui_abi::*;
        let editor = [
            RIBBON_REGION_HEADER,
            RIBBON_REGION_COMMANDS,
            RIBBON_REGION_DIVIDER,
        ];
        let compact = [RIBBON_REGION_HEADER, RIBBON_REGION_DIVIDER, 0];
        assert_eq!(
            ribbon_regions(false, false, Kind::Spreadsheet, 1100., true),
            (RIBBON_HEADER_SPLIT_TABS | RIBBON_COMPACT_SHEET_HOME, editor)
        );
        assert_eq!(
            ribbon_regions(false, false, Kind::Presentation, 1100., false),
            (RIBBON_HEADER_SPLIT_TABS, editor)
        );
        assert_eq!(
            ribbon_regions(false, false, Kind::Spreadsheet, 1100., false),
            (RIBBON_COMPACT_SHEET_HOME, editor)
        );
        assert_eq!(
            ribbon_regions(false, false, Kind::Spreadsheet, 1200., false),
            (RIBBON_COMPACT_SHEET_HOME, editor)
        );
        assert_eq!(
            ribbon_regions(false, false, Kind::Spreadsheet, 960., false),
            (RIBBON_COMPACT_SHEET_HOME, editor)
        );
        assert_eq!(
            ribbon_regions(false, false, Kind::Spreadsheet, 1240., false),
            (0, editor)
        );
        assert_eq!(
            ribbon_regions(false, false, Kind::Document, 919., false),
            (RIBBON_HEADER_SPLIT_TABS, editor)
        );
        assert_eq!(
            ribbon_regions(false, true, Kind::Spreadsheet, 960., false),
            (0, compact)
        );
        assert_eq!(
            ribbon_regions(true, false, Kind::Spreadsheet, 960., false),
            (
                RIBBON_HEADER_WRAP | RIBBON_HEADER_SHEET_SCOPE | RIBBON_HEADER_COMPACT_PREVIEW,
                compact,
            )
        );
        assert_eq!(
            ribbon_regions(true, false, Kind::Spreadsheet, 1200., false),
            (RIBBON_HEADER_WRAP | RIBBON_HEADER_SHEET_SCOPE, compact)
        );
        assert_eq!(
            ribbon_regions(true, true, Kind::Document, 640., false),
            (RIBBON_HEADER_WRAP | RIBBON_HEADER_COMPACT_PREVIEW, compact)
        );
    }

    #[test]
    fn bundled_guest_orders_visible_ribbon_tabs() {
        assert_eq!(
            ribbon_tab_order((1 << 14) | (1 << 6) | 1).collect::<Vec<_>>(),
            [0, 6, 14]
        );
        assert!(ribbon_tab_order(0).next().is_none());
        assert!(ribbon_tab_order(u32::MAX).eq(0..RIBBON_TAB_COUNT));
    }

    #[test]
    fn bundled_guest_styles_the_selected_ribbon_tab_and_file_tab() {
        let expanded = ribbon_tab_appearance("ホーム", false);
        assert_eq!(
            (expanded.selected, expanded.tinted, expanded.surface),
            (2, 3, 2)
        );
        let collapsed = ribbon_tab_appearance("ホーム", true);
        assert_eq!(
            (collapsed.selected, collapsed.tinted, collapsed.surface),
            (2, 3, 0)
        );
        let file = ribbon_tab_appearance("ファイル", false);
        assert_eq!((file.selected, file.tinted, file.surface), (1, 1, 1));
        let missing = ribbon_tab_appearance("", false);
        assert_eq!(
            (missing.selected, missing.tinted, missing.surface),
            (0, 1, 0)
        );
    }

    #[test]
    fn bundled_guest_selects_actions_for_ribbon_tab_clicks() {
        use crate::ui_abi::*;
        let sheet = Kind::Spreadsheet;
        let word = Kind::Document;
        assert_eq!(
            ribbon_tab_actions("表示", sheet, false, true),
            RIBBON_SELECT_INITIAL_PHONETIC
        );
        assert_eq!(
            ribbon_tab_actions("ページ レイアウト", sheet, true, true),
            RIBBON_PRIORITIZE_PRINT_TITLES
        );
        assert_eq!(
            ribbon_tab_actions("検索と置換", word, true, true),
            RIBBON_RESET_HEADER | RIBBON_FOCUS_FIND
        );
        assert_eq!(ribbon_tab_actions("検索と置換", word, false, false), 0);
    }

    #[test]
    fn bundled_guest_falls_back_to_file_when_a_chart_sheet_hides_the_active_tab() {
        let visible = ribbon_visibility(Kind::Spreadsheet, true, false, false, true);
        assert_eq!(ribbon_active_tab("ホーム", visible, true), "ファイル");
        assert_eq!(ribbon_active_tab("", visible, true), "ファイル");
        assert_eq!(
            ribbon_active_tab("グラフの書式", visible, true),
            "グラフの書式"
        );
        assert_eq!(ribbon_active_tab("ホーム", visible, false), "ホーム");
    }

    #[test]
    fn bundled_guest_selects_command_layout_for_tab_and_document_kind() {
        let sheet = Kind::Spreadsheet;
        let home = ribbon_command_layout("ホーム", sheet, false);
        assert_eq!((home.height, home.home), (136, true));
        assert!(home.horizontal_wheel);
        assert_eq!(home.children, [1, 2, 3]);
        assert_eq!(
            (home.horizontal, home.vertical, home.padding),
            ([5, 3], [0, 0], [0, 7])
        );
        let page = ribbon_command_layout("ページ レイアウト", sheet, false);
        assert!(!page.horizontal_wheel);
        assert_eq!((page.height, page.home), (160, false));
        assert_eq!(
            (page.horizontal, page.vertical, page.padding),
            ([5, 3], [7, 4], [7, 7])
        );
        assert_eq!(
            ribbon_command_layout("ページ レイアウト", Kind::Document, false).height,
            144
        );
        for tab in ["グラフの書式", "グラフの系列", "図形の書式", "画像の書式"] {
            let normal = ribbon_command_layout(tab, sheet, false);
            let details = ribbon_command_layout(tab, sheet, true);
            assert!(normal.fixed_height && details.fixed_height);
            assert_eq!(normal.can_expand, tab != "画像の書式");
            assert_eq!(normal.can_expand, details.can_expand);
            assert_eq!(normal.padding, [7, 4]);
            assert_eq!(normal.height, u32::from(crate::ui_abi::SHEET_COMMAND_HEIGHT));
            assert_eq!(details.height > normal.height, normal.can_expand);
        }
        for tab in ["グラフの書式", "図形の書式", "画像の書式"] {
            let compact = ribbon_layout_for_mode(tab, sheet, false, true);
            let expanded = ribbon_layout_for_mode(tab, sheet, true, true);
            assert_eq!(compact.height, u32::from(crate::ui_abi::SINGLE_ROW_DRAW_HEIGHT));
            assert!(compact.can_expand && expanded.can_expand && expanded.height > compact.height);
        }
        assert_eq!(
            ribbon_layout_for_mode("グラフの系列", sheet, false, true).height,
            u32::from(crate::ui_abi::SHEET_COMMAND_HEIGHT),
        );
        let view = ribbon_command_layout("表示", sheet, false);
        let data = ribbon_command_layout("データ", sheet, false);
        assert_eq!((data.height, data.fixed_height, data.padding), (102, true, [7, 4]));
        let edit = ribbon_layout_for_mode("データ", sheet, false, true);
        assert_eq!(edit.height, u32::from(crate::ui_abi::SINGLE_ROW_DRAW_HEIGHT));
        assert!(edit.fixed_height && !edit.can_expand);
        assert_eq!(edit.vertical, [0, 0]);
        assert!(!data.can_expand && !view.can_expand);
        assert!(!view.fixed_height);
        assert!(ribbon_command_layout("セルの書式", sheet, false).horizontal_wheel);
        assert_eq!((view.height, view.padding), (160, [7, 7]));
        assert_eq!(ribbon_command_layout("", sheet, false).height, 144);
    }

    #[test]
    fn bundled_guest_shows_tab_scroll_only_below_the_required_width() {
        let strip = ribbon_strip();
        assert_eq!(strip.height, 56);
        for kind in [Kind::Spreadsheet, Kind::Document, Kind::Presentation] {
            for context in [false, true] {
                let visible = ribbon_visibility(kind, context, context, context, false);
                let widths = (0..RIBBON_TAB_COUNT)
                    .filter(|index| visible & (1 << index) != 0)
                    .map(|index| f32::from(ribbon_tab(index).width));
                let required =
                    widths.clone().sum::<f32>() + strip.spacing * (widths.count() - 1) as f32;
                use crate::ui_abi::{RIBBON_TAB_LIST, RIBBON_TAB_NEXT, RIBBON_TAB_PREVIOUS};
                assert_eq!(
                    ribbon_tab_viewport(visible, required - 0.25),
                    Some((2, [RIBBON_TAB_PREVIOUS, RIBBON_TAB_LIST, RIBBON_TAB_NEXT]))
                );
                assert!(ribbon_tab_viewport(visible, required).is_none());
                assert!(ribbon_tab_viewport(visible, required + 0.25).is_none());
            }
        }
        assert!(ribbon_tab_viewport(0, 0.).is_none());
    }

    #[test]
    fn bundled_guest_pages_from_the_first_clipped_tab() {
        let spacing = ribbon_strip().spacing;
        let second = f32::from(ribbon_tab(0).width) + spacing;
        let third = second + f32::from(ribbon_tab(2).width) + spacing;
        let visible = 0b1101;
        let width = third + 12.;
        let content = third + f32::from(ribbon_tab(3).width);
        let end = content - width;
        assert_eq!(ribbon_tab_page(visible, 0., width, content, true), end);
        assert_eq!(ribbon_tab_page(visible, end, width, content, true), end);
        assert_eq!(ribbon_tab_page(visible, end, width, content, false), 0.);
        assert_eq!(ribbon_tab_page(visible, 0., width, content, false), 0.);
    }

    #[test]
    fn bundled_guest_pages_through_a_tab_wider_than_its_viewport() {
        let visible = 1 << 6;
        let width = 16.;
        let content = f32::from(ribbon_tab(6).width);
        let end = content - width;
        assert_eq!(ribbon_tab_page(visible, 0., width, content, true), width);
        assert_eq!(ribbon_tab_page(visible, width, width, content, true), 2. * width);
        assert_eq!(
            ribbon_tab_page(visible, 2. * width, width, content, true),
            3. * width
        );
        assert_eq!(
            ribbon_tab_page(visible, 3. * width, width, content, true),
            4. * width
        );
        assert_eq!(ribbon_tab_page(visible, 4. * width, width, content, true), end);
        assert_eq!(ribbon_tab_page(visible, end, width, content, true), end);
        assert_eq!(ribbon_tab_page(visible, end, width, content, false), end - width);
        assert_eq!(ribbon_tab_page(visible, width, width, content, false), 0.);
    }

    #[test]
    fn bundled_guest_supplies_utf8_captions_tooltips_and_button_sizes() {
        use HeaderItem::*;
        for (item, label, width, height) in [
            (Open, "開く", 54, 52),
            (Save, "保存", 54, 52),
            (Undo, "戻す", 54, 52),
            (Redo, "やり直す", 68, 52),
            (Preview, "印刷確認", 68, 52),
            (PreviousPage, "前ページ", 68, 52),
            (NextPage, "次ページ", 68, 52),
            (Edit, "編集に戻る", 83, 52),
            (Expand, "展開", 77, 52),
            (Collapse, "最小化", 77, 52),
        ] {
            let button = header_button(item);
            assert_eq!(
                (&*button.label, button.width, button.height),
                (label, width, height)
            );
            assert!(button.icon_size > button.text_size);
            assert!(!button.icon.is_empty(), "{item:?}");
            let iced::widget::image::Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } = &button.raster
            else {
                panic!("expected RGBA pixels for {item:?}");
            };
            let side = crate::ui_abi::HEADER_RASTER_SIDE;
            assert_eq!([*width as usize, *height as usize], [side; 2]);
            assert_eq!(pixels.len(), side * side * 4);
            assert!(
                pixels
                    .chunks_exact(4)
                    .any(|pixel| pixel == [51, 65, 81, 255])
            );
            assert!(
                pixels
                    .chunks_exact(4)
                    .any(|pixel| (1..255).contains(&pixel[3]))
            );
            assert!(std::ptr::eq(button, header_button(item)));
        }
        assert_eq!(header_button(Expand).tooltip, "リボンを表示 (Ctrl+F1)");
        assert_eq!(
            header_button(PreviousPage).icon,
            [[1, 23, 13, 3, 13], [1, 10, 6, 3, 13], [1, 10, 20, 3, 13]]
        );
    }

    #[test]
    fn bundled_guest_orders_word_sections_and_slide_print_groups() {
        use SectionGroup::*;
        assert_eq!(
            ribbon_sections(
                Kind::Document,
                [Columns, Gutter, PageNumber, LineNumbers, SectionBreak]
            )
            .collect::<Vec<_>>(),
            [LineNumbers, SectionBreak, PageNumber, Gutter, Columns]
        );
        assert_eq!(ribbon_sections(Kind::Document, []).count(), 0);
        assert_eq!(
            ribbon_sections(Kind::Presentation, []).collect::<Vec<_>>(),
            [
                SlidePrint,
                SlidePdf,
                SlideSize,
                SlidePaper,
                SlideMargins,
                SlideTarget,
                SlideHandout
            ]
        );
    }

    #[test]
    fn bundled_guest_keeps_all_print_groups_in_order_for_legacy_and_modern_sheets() {
        use PrintGroup::*;
        let modern = [
            Output,
            Scale,
            Range,
            Setup,
            PaperSize,
            Margins,
            FitPages,
            RowHeadings,
            ColumnHeadings,
            HeaderFooter,
            HeaderVariants,
            Placement,
            Items,
            FirstPage,
        ];
        assert_eq!(
            ribbon_print(Kind::Spreadsheet, false, false, false).collect::<Vec<_>>(),
            modern
        );
        assert_eq!(
            ribbon_print(Kind::Spreadsheet, true, false, false).collect::<Vec<_>>(),
            [&modern[..4], &[PartialBreaks], &modern[4..]].concat()
        );
        assert_eq!(
            ribbon_print(Kind::Document, false, false, false).collect::<Vec<_>>(),
            [Output, Setup, PaperSize, Margins, Scale]
        );
        assert!(
            ribbon_print(Kind::Presentation, true, false, false)
                .next()
                .is_none()
        );
        assert_eq!(
            ribbon_print(Kind::Spreadsheet, true, true, true).collect::<Vec<_>>(),
            [
                Output,
                Setup,
                ChartSize,
                Placement,
                PaperSize,
                Margins,
                HeaderFooter,
                HeaderVariants,
                FirstPage
            ]
        );
        assert_eq!(print_group(ChartSize).label, "グラフの印刷サイズ");
        let repair: Vec<_> = ribbon_print(Kind::Spreadsheet, true, false, true).collect();
        assert_eq!(
            &repair[..7],
            &[
                RowHeadings,
                ColumnHeadings,
                Output,
                Scale,
                Range,
                Setup,
                PartialBreaks
            ]
        );
        assert!(
            repair[7..].iter().copied().eq(modern
                .into_iter()
                .skip(4)
                .filter(|group| { !matches!(group, RowHeadings | ColumnHeadings) }))
        );
        for group in ribbon_print(Kind::Spreadsheet, true, false, false) {
            let spec = print_group(group);
            assert!(!spec.label.is_empty());
            assert_eq!(spec.header_format, group == HeaderFooter);
            assert_eq!(spec.separator, !matches!(group, RowHeadings | HeaderFooter));
        }
        assert_eq!(print_group(PaperSize).label, "用紙寸法 mm");
        assert_eq!(print_group(HeaderFooter).label, "ヘッダー / フッター");
        for field in PrintField::ALL {
            let spec = print_field(field);
            assert!(!spec.label.is_empty());
            assert!(spec.width > 0);
            if matches!(field, PrintField::Copies | PrintField::OutputPages) {
                assert_eq!(spec.text_size, 16.);
                assert_eq!(spec.padding, [4, 6]);
            } else {
                assert_eq!(
                    spec.text_size,
                    f32::from(crate::ui_abi::RIBBON_FIELD_TEXT_SIZE)
                );
                let padding = match field {
                    PrintField::SheetScopeCompact | PrintField::SheetMenuCompact => [4, 4],
                    _ => crate::ui_abi::RIBBON_FIELD_PADDING.map(u16::from),
                };
                assert_eq!(spec.padding, padding);
            }
        }
        assert_eq!(print_field(PrintField::PaperWidth).label, "幅");
        for (item, label, width) in [
            (PrintField::SheetScope, "印刷対象", 192),
            (PrintField::SheetScopeCompact, "印刷対象", 176),
            (PrintField::SheetMenu, "追加・解除（{count}件）", 230),
            (PrintField::SheetMenuCompact, "シート {count}件", 156),
        ] {
            let field = print_field(item);
            assert_eq!((&*field.label, field.width), (label, width));
        }
        assert!(
            print_field(PrintField::FitTall)
                .hint
                .contains("制限しません")
        );
        for toggle in PrintToggle::ALL {
            let spec = print_toggle(toggle);
            assert!(!spec.label.is_empty());
            assert!(spec.size >= 13. && spec.text_size >= 10.);
        }
        let ignore_area = print_toggle(PrintToggle::IgnoreArea);
        assert_eq!(ignore_area.label, "範囲を無視");
        assert_eq!(ignore_area.text_size, 16.);
        use PrintTarget::{ChosenSheets, CurrentSheet, SelectedChart, Selection, Workbook};
        let sheet = print_target_controls(false, true, CurrentSheet);
        assert_eq!(sheet.options, PrintTarget::ALL);
        assert!(sheet.ignore_area && !sheet.sheet_menu);
        let selection = print_target_controls(false, false, Selection);
        assert_eq!(selection.options, &PrintTarget::ALL[..4]);
        assert!(!selection.ignore_area && !selection.sheet_menu);
        let chart = print_target_controls(true, true, CurrentSheet);
        assert_eq!(chart.options, &PrintTarget::ALL[..3]);
        assert!(!chart.ignore_area && !chart.sheet_menu);
        for incompatible in [Selection, SelectedChart] {
            assert_eq!(effective_print_target(true, incompatible), CurrentSheet);
            let chart = print_target_controls(true, true, incompatible);
            assert_eq!(chart.current, CurrentSheet);
            assert!(!chart.ignore_area && !chart.sheet_menu);
            assert_eq!(effective_print_target(false, incompatible), incompatible);
        }
        let chosen = print_target_controls(true, false, ChosenSheets);
        assert!(chosen.ignore_area && chosen.sheet_menu);
        assert!(print_target_controls(true, false, Workbook).ignore_area);
        assert!(!print_target_controls(false, true, SelectedChart).ignore_area);
        assert_eq!(
            print_target_label(PrintTarget::SelectedChart),
            "選択したグラフ"
        );
        assert_eq!(
            slide_print_target_options(false),
            &SlidePrintTarget::ALL[..3]
        );
        assert_eq!(slide_print_target_options(true), SlidePrintTarget::ALL);
        assert_eq!(
            slide_print_target_label(SlidePrintTarget::SavedShow),
            "保存済みショー"
        );
        for item in PrintButton::ALL {
            let button = print_button(item);
            assert!(!button.label.is_empty());
            assert_eq!(
                (button.height, button.icon_size, button.text_size),
                (60, 24., 15.)
            );
            assert!(
                button
                    .icon
                    .iter()
                    .all(|[opcode, ..]| (1..=8).contains(opcode))
            );
        }
        assert_eq!(print_button(PrintButton::ActualSize).label, "原寸 100%");
        assert_eq!(
            print_button(PrintButton::Print).icon,
            file_button(FileCommand::Print).icon
        );
        assert_eq!(
            print_button(PrintButton::Pdf).icon,
            file_button(FileCommand::Pdf).icon
        );
    }

    #[test]
    fn bundled_guest_routes_only_commands_available_for_the_document() {
        use FileCommand::*;
        assert_eq!(
            ribbon_file_commands(Kind::Spreadsheet, FileGroup::Output).collect::<Vec<_>>(),
            [Preview, Pdf, Print, Close]
        );
        assert_eq!(
            ribbon_file_commands(Kind::Presentation, FileGroup::SlideOutput).collect::<Vec<_>>(),
            [Preview, SlidePdf, HandoutPdf, Print, Close]
        );
        assert_eq!(ribbon_file_activate(Kind::Spreadsheet, HandoutPdf), None);
        assert_eq!(ribbon_file_activate(Kind::Document, SlidePdf), None);
        assert_eq!(
            ribbon_file_activate(Kind::Presentation, SlidePdf),
            Some(Pdf)
        );
        assert_eq!(
            ribbon_file_activate(Kind::Presentation, HandoutPdf),
            Some(HandoutPdf)
        );
        assert_eq!(
            ribbon_file_activate(Kind::Document, OpenPath),
            Some(OpenPath)
        );
    }

    #[test]
    fn bundled_guest_orders_file_groups_for_each_document_kind() {
        use FileGroup::*;
        for (kind, target, output) in [
            (Kind::Spreadsheet, SheetTarget, Output),
            (Kind::Document, DocumentTarget, Output),
            (Kind::Presentation, SlideTarget, SlideOutput),
        ] {
            assert_eq!(
                ribbon_file(kind, false).collect::<Vec<_>>(),
                [
                    Create, Separator, Storage, Separator, output, Separator, target, Pages,
                    Separator, Path
                ]
            );
            assert_eq!(
                ribbon_file(kind, true).collect::<Vec<_>>(),
                [
                    Path, Separator, Create, Separator, Storage, Separator, output, Separator,
                    target, Pages
                ]
            );
        }
    }

    #[test]
    fn bundled_guest_projects_document_tabs_and_context_independently() {
        let base = ribbon_visibility(Kind::Presentation, false, false, false, false);
        assert_eq!(base, 0b100_0010_0100_0111);
        assert_eq!(
            ribbon_visibility(Kind::Spreadsheet, true, true, true, false) ^ base,
            0b11_1101_1010_1000,
        );
        assert_eq!(
            ribbon_visibility(Kind::Document, false, true, false, false) ^ base,
            (1 << 4) | (1 << 7) | (1 << 12),
        );
        assert!(!ribbon_collapsed(true, false));
        assert!(ribbon_collapsed(false, true));
        assert!(!ribbon_collapsed(true, true));
    }

    #[test]
    fn bundled_guest_orders_header_and_disables_unavailable_pages() {
        use HeaderItem::*;

        let common = [Open, Save, Undo, Redo, Preview, Divider, Tabs].map(|item| (item, true));
        let editing: Vec<_> = ribbon_header(false, false, false, false, false, 0, 0).collect();
        assert_eq!(editing, [common.as_slice(), &[(Collapse, true)]].concat());
        let readonly: Vec<_> = ribbon_header(false, false, false, false, true, 0, 0)
            .filter(|(_, enabled)| !enabled)
            .collect();
        assert_eq!(readonly, [(Save, false), (Undo, false), (Redo, false)]);
        let presentation: Vec<_> = ribbon_header(false, true, true, true, false, 0, 0).collect();
        assert_eq!(
            presentation,
            [
                common.as_slice(),
                &[(Documents, true), (Slides, true), (Expand, true)]
            ]
            .concat()
        );
        assert_eq!(
            ribbon_header(true, true, true, false, true, 1, 1).collect::<Vec<_>>(),
            [
                (PreviewActions, true),
                (Divider, true),
                (PageCounter, true),
                (PreviewZoom, true),
                (Edit, true),
            ]
        );
        for (page, pages, previous, next) in [
            (0, 0, false, false),
            (1, 3, false, true),
            (2, 3, true, true),
            (3, 3, true, false),
        ] {
            let preview: Vec<_> =
                ribbon_header(true, true, true, false, true, page, pages).collect();
            assert_eq!(
                preview,
                [
                    (PreviewActions, true),
                    (Divider, true),
                    (PreviousPage, previous),
                    (PageCounter, true),
                    (NextPage, next),
                    (PreviewZoom, true),
                    (Edit, true),
                ]
            );
        }
    }
}

pub(super) fn show_target(action: crate::ui_abi::ShowAction, position: usize, count: usize) -> Option<usize> {
    let page = UI.with_borrow_mut(|ui| {
        ui.show_target.call(&mut ui.store, (action as u32, position as u32, count as u32))
            .expect("navigate slide show in Wasm")
    });
    (page as usize).checked_sub(1)
}
