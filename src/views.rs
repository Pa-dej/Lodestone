use crate::{
    app::{Action as Act, *},
    engine::*,
};
use kit_ui::{
    feedback::Feedback,
    gpui::{prelude::*, *},
    theme::{Theme, Tone},
    widgets::*,
    Escape, TabNext, TabPrevious,
};

pub(crate) const SIDEBAR_WIDTH: f32 = 96.;

impl Lodestone {
    fn btn(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        role: Button,
        action: Act,
        cx: &Context<Self>,
    ) -> Feedback {
        let blocked = self.busy && !matches!(action, Act::Dismiss);
        let b = button(
            id,
            div().whitespace_nowrap().child(label.into()),
            role,
            self.theme(),
            true,
        )
        .press_effect()
        .tab_index(0);
        if blocked {
            b.disabled()
        } else {
            b.cursor_pointer()
                .on_click(cx.listener(move |this, event, window, cx| {
                    this.click_action(action.clone(), event, window, cx)
                }))
        }
    }
    fn input(&self, key: &'static str, label: &'static str, cx: &Context<Self>) -> Div {
        let t = self.theme();
        field(
            label,
            input_frame(key, &self.fields[key], None, false, t, true, cx),
            None,
            t,
        )
        .flex_1()
    }
    fn toggle(&self, id: &'static str, title: &'static str, on: bool, cx: &Context<Self>) -> Div {
        let theme = self.theme();
        div().child(
            Feedback::new(id, choice(title, on, Choice::Switch, theme, true), true)
                .fill(Rgba::default(), rgb(theme.raised), rgb(theme.accent_soft))
                .press_effect()
                .tab_index(0)
                .cursor_pointer()
                .on_click(
                    cx.listener(move |app, _, window, cx| app.act(Act::Toggle(id), window, cx)),
                ),
        )
    }

    fn set_trail_opacity(&mut self, x: Pixels, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let travel = (bounds.size.width - px(16.)).max(px(1.));
        let ratio = ((x - bounds.left() - px(8.)) / travel).clamp(0., 1.);
        self.settings.trail_opacity = (ratio * 100.).round() as u8;
        self.update_terminals(cx);
    }

    fn finish_opacity(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.dragging_opacity) {
            self.persist();
            cx.notify();
        }
    }

    fn opacity_slider(&self, theme: Theme, cx: &Context<Self>) -> Div {
        use std::{cell::Cell, rc::Rc};
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let measure = bounds.clone();
        let press = bounds.clone();
        let percent = self.settings.trail_opacity.min(100);
        col()
            .gap_1()
            .px_1()
            .child(
                row()
                    .justify_between()
                    .child(note(
                        self.tr("Непрозрачность следа курсора", "Cursor trail opacity"),
                        theme,
                    ))
                    .child(
                        div()
                            .text_color(rgb(theme.accent))
                            .child(format!("{percent}%")),
                    ),
            )
            .child(
                div()
                    .relative()
                    .id("trail-opacity")
                    .h(px(24.))
                    .w_full()
                    .cursor_pointer()
                    .child(
                        canvas(|_, _, _| (), move |b, _, _, _| measure.set(b))
                            .absolute()
                            .inset_0(),
                    )
                    .child(slider_track(
                        percent as f32 / 100.,
                        theme,
                        !self.dragging_opacity,
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                            app.dragging_opacity = true;
                            app.set_trail_opacity(event.position.x, press.get(), cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(move |app, event: &MouseMoveEvent, _, cx| {
                        if app.dragging_opacity && event.dragging() {
                            app.set_trail_opacity(event.position.x, bounds.get(), cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|app, _, _, cx| app.finish_opacity(cx)),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|app, _, _, cx| app.finish_opacity(cx)),
                    ),
            )
    }

    pub fn wheel(&mut self, event: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        let dy = event.delta.pixel_delta(window.line_height()).y;
        if self.scroll.move_by(
            dy,
            (!event.delta.precise()).then_some(kit_ui::motion::SCROLL),
        ) {
            cx.notify();
        }
        cx.stop_propagation();
    }
    fn sidebar(&self, t: Theme, cx: &Context<Self>) -> Div {
        let console = if let Page::Console(id) = &self.page {
            id.clone()
        } else {
            self.tabs
                .last
                .clone()
                .or_else(|| {
                    self.servers
                        .iter()
                        .find(|s| s.running)
                        .map(|s| s.id.clone())
                })
                .unwrap_or_else(|| "shell-main".into())
        };
        let nav = |id: &'static str,
                   icon: &'static str,
                   label: &'static str,
                   page: Page,
                   active: bool| {
            let base = if active { t.accent_soft } else { t.panel };
            let button = Feedback::new(
                id,
                col()
                    .w_full()
                    .h(px(68.))
                    .gap(px(6.))
                    .items_center()
                    .justify_center()
                    .rounded(px(12.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(rgb(if active { t.accent } else { t.ink }))
                    .child(svg().path(icon).size(px(22.)).flex_shrink_0())
                    .child(label),
                true,
            )
            .fill(
                rgb(base),
                rgb(kit_ui::theme::mix(base, t.accent, 0.10)),
                rgb(kit_ui::theme::mix(base, t.accent, 0.18)),
            )
            .press_effect()
            .tab_index(0);
            if self.busy {
                button.disabled()
            } else {
                button
                    .cursor_pointer()
                    .on_click(cx.listener(move |app, event, window, cx| {
                        app.click_action(Act::Go(page.clone()), event, window, cx)
                    }))
            }
        };
        let terminal = matches!(self.page, Page::Console(_));
        let settings = self.page == Page::Settings;
        col()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .px(px(8.))
            .py(px(14.))
            .gap(px(6.))
            .bg(rgb(t.panel))
            .border_r_1()
            .border_color(rgb(t.border))
            .child(
                div().py(px(10.)).mb(px(10.)).child(
                    svg()
                        .path("lodestone")
                        .size(px(34.))
                        .text_color(rgb(t.accent)),
                ),
            )
            .child(nav(
                "home",
                "database",
                self.tr("Серверы", "Servers"),
                Page::Home,
                !terminal && !settings,
            ))
            .child(nav(
                "console",
                "terminal",
                self.tr("Консоль", "Console"),
                Page::Console(console),
                terminal,
            ))
            .child(div().flex_1())
            .when(self.busy, |el| {
                el.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(t.muted))
                        .child(self.tr("Загрузка…", "Working…")),
                )
            })
            .child(nav(
                "settings",
                "gear",
                self.tr("Настройки", "Settings"),
                Page::Settings,
                settings,
            ))
    }
    pub fn title(&self, label: impl Into<SharedString>, t: Theme) -> Div {
        heading(label, t).text_size(px(26.)).line_height(px(34.))
    }
    fn power(&self, s: &ServerConfig, cx: &Context<Self>) -> Feedback {
        if s.running {
            self.btn(
                "stop",
                self.tr("Стоп", "Stop"),
                Button::Danger,
                Act::Stop(s.id.clone()),
                cx,
            )
        } else {
            self.btn(
                "start",
                self.tr("Запустить", "Start"),
                Button::Primary,
                Act::Start(s.id.clone()),
                cx,
            )
        }
    }
    fn settings_view(&self, t: Theme, cx: &Context<Self>) -> Div {
        let s = &self.settings;
        col()
            .w_full()
            .max_w(px(760.))
            .gap_5()
            .child(self.title(self.tr("Настройки", "Settings"), t))
            .child(
                card(t)
                    .gap_4()
                    .child(heading(self.tr("Интерфейс", "Appearance"), t))
                    .child(line(t))
                    .child(
                        row()
                            .justify_between()
                            .child(self.tr("Язык", "Language"))
                            .child(self.btn(
                                "lang",
                                self.tr("Русский", "English"),
                                Button::Secondary,
                                Act::Toggle("language"),
                                cx,
                            )),
                    )
                    .child(self.toggle(
                        "light",
                        self.tr("Светлая тема", "Light theme"),
                        s.light,
                        cx,
                    ))
                    .child(self.toggle("kitty_trail", "Kitty cursor trail", s.kitty_trail, cx))
                    .when(s.kitty_trail, |panel| {
                        panel.child(self.opacity_slider(t, cx))
                    }),
            )
            .child(
                card(t)
                    .gap_4()
                    .child(heading(
                        self.tr("Запуск и завершение", "Startup and shutdown"),
                        t,
                    ))
                    .child(line(t))
                    .child(self.toggle(
                        "auto",
                        self.tr(
                            "Запускать серверы вместе с Lodestone",
                            "Start servers with Lodestone",
                        ),
                        s.autostart_servers,
                        cx,
                    ))
                    .when(self.tray_available(), |el| {
                        el.child(self.toggle(
                            "tray",
                            self.tr("При закрытии сворачивать в трей", "Close to system tray"),
                            s.minimize_to_tray,
                            cx,
                        ))
                    })
                    .child(self.toggle(
                        "kill",
                        self.tr(
                            "Завершать процессы серверов при выходе",
                            "Terminate server processes on exit",
                        ),
                        s.kill_server_processes_on_exit,
                        cx,
                    )),
            )
            .child(note(
                format!("Lodestone   {}    ·    GPUI", env!("CARGO_PKG_VERSION")),
                t,
            ))
    }
    fn tray_available(&self) -> bool {
        #[cfg(windows)]
        {
            self.tray.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
    fn cancel(&self, cx: &Context<Self>) -> Feedback {
        self.btn(
            "cancel",
            self.tr("Отмена", "Cancel"),
            Button::Secondary,
            Act::Go(Page::Home),
            cx,
        )
    }
    fn form(&self, t: Theme, cx: &Context<Self>) -> Div {
        let new = self.page == Page::Create;
        let proxy = is_proxy_core(&self.core.to_lowercase());
        let mut content = col().w_full().max_w(px(900.)).gap_4().child(
            row()
                .justify_between()
                .child(self.title(
                    if new {
                        self.tr("Новый сервер", "New server")
                    } else {
                        self.tr("Профиль сервера", "Server profile")
                    },
                    t,
                ))
                .child(self.cancel(cx)),
        );
        if new {
            let query = self.value("version", cx);
            let exact = self.versions.contains(&query);
            content = content.child(
                card(t)
                    .child(heading(self.tr("Ядро", "Server core"), t))
                    .child(row().flex_wrap().children(CORES.iter().map(|&core| {
                        self.btn(
                            core,
                            core,
                            if core == self.core {
                                Button::Primary
                            } else {
                                Button::Secondary
                            },
                            Act::Core(core),
                            cx,
                        )
                    })))
                    .child(
                        row()
                            .items_end()
                            .child(self.input("version", self.tr("Версия", "Version"), cx))
                            .child(
                                row()
                                    .id("versions")
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_x_scroll()
                                    .gap_1()
                                    .children(
                                        self.versions
                                            .iter()
                                            .filter(|v| exact || v.starts_with(&query))
                                            .take(60)
                                            .enumerate()
                                            .map(|(i, v)| {
                                                self.btn(
                                                    ("version", i),
                                                    v.clone(),
                                                    if *v == query {
                                                        Button::Secondary
                                                    } else {
                                                        Button::Ghost
                                                    },
                                                    Act::Version(v.clone()),
                                                    cx,
                                                )
                                                .flex_shrink_0()
                                            }),
                                    ),
                            )
                            .when(self.loading, |el| {
                                el.child(note(self.tr("Загрузка…", "Loading…"), t))
                            }),
                    ),
            );
        }
        let mut profile = card(t)
            .gap_4()
            .child(
                row()
                    .child(self.input("name", self.tr("Название", "Name"), cx))
                    .child(self.input("port", self.tr("Порт", "Port"), cx))
                    .child(self.input("ram", self.tr("Память, МБ", "Memory, MB"), cx)),
            )
            .child(note(
                format!("RAM   {} – {} MB", self.limits.min_mb, self.limits.max_mb),
                t,
            ))
            .child(self.input("jvm", self.tr("Аргументы JVM", "JVM arguments"), cx))
            .child(self.input(
                "motd",
                self.tr("Описание сервера (MOTD)", "Server description (MOTD)"),
                cx,
            ));
        if new && !proxy {
            profile = profile
                .child(line(t))
                .child(
                    row()
                        .items_end()
                        .gap_4()
                        .child(self.input(
                            "distance",
                            self.tr("Дальность обзора", "View distance"),
                            cx,
                        ))
                        .child(self.btn(
                            "mode",
                            format!("{} · {}", self.tr("Режим", "Mode"), self.options.gamemode),
                            Button::Secondary,
                            Act::Cycle("mode"),
                            cx,
                        ))
                        .child(self.btn(
                            "difficulty",
                            format!(
                                "{} · {}",
                                self.tr("Сложность", "Difficulty"),
                                self.options.difficulty
                            ),
                            Button::Secondary,
                            Act::Cycle("difficulty"),
                            cx,
                        )),
                )
                .child(
                    row()
                        .gap_6()
                        .child(
                            self.toggle(
                                "online",
                                self.tr("Проверка аккаунтов", "Online mode"),
                                self.options.online_mode,
                                cx,
                            )
                            .flex_1(),
                        )
                        .child(self.toggle("pvp", "PvP", self.options.pvp, cx).flex_1()),
                );
        }
        content = content.child(profile);
        if let Page::Edit(id) = &self.page {
            content = content.child(
                row()
                    .child(self.btn(
                        "folder",
                        self.tr("Открыть папку", "Open folder"),
                        Button::Secondary,
                        Act::Folder(id.clone()),
                        cx,
                    ))
                    .when(!proxy, |el| {
                        el.child(self.btn(
                            "props",
                            "server.properties",
                            Button::Secondary,
                            Act::Go(Page::Properties(id.clone())),
                            cx,
                        ))
                    })
                    .child(div().flex_1())
                    .child(self.btn(
                        "delete",
                        self.tr("Удалить", "Delete"),
                        Button::Danger,
                        Act::Go(Page::Delete(id.clone())),
                        cx,
                    )),
            );
        }
        if let Some(d) = &self.download {
            content = content.child(
                card(t)
                    .child(note(
                        format!(
                            "{}   ·   {:.0}%   ·   {:.1} MB/s",
                            d.filename, d.percent, d.speed_mbps
                        ),
                        t,
                    ))
                    .child(progress(d.percent as f32, t)),
            );
        }
        content.child(
            row()
                .justify_end()
                .when(new && !proxy, |el| {
                    el.child(note(
                        self.tr(
                            "Создавая сервер, вы принимаете Minecraft EULA.",
                            "Creating a server accepts the Minecraft EULA.",
                        ),
                        t,
                    ))
                })
                .when(!self.loading || new, |el| {
                    el.child(self.btn(
                        "submit",
                        if new {
                            self.tr("Создать", "Create")
                        } else {
                            self.tr("Сохранить", "Save")
                        },
                        Button::Primary,
                        Act::Submit,
                        cx,
                    ))
                }),
        )
    }
    fn properties_view(&self, t: Theme, cx: &Context<Self>) -> Div {
        let query = self.value("filter", cx).to_lowercase();
        col()
            .size_full()
            .gap_4()
            .child(
                row()
                    .child(self.title("server.properties", t))
                    .child(div().flex_1())
                    .child(self.cancel(cx))
                    .when(!self.properties.is_empty(), |el| {
                        el.child(self.btn(
                            "save",
                            self.tr("Сохранить", "Save"),
                            Button::Primary,
                            Act::Submit,
                            cx,
                        ))
                    }),
            )
            .child(input_frame(
                "filter",
                &self.fields["filter"],
                Some(note(self.tr("Поиск", "Search"), t)),
                false,
                t,
                true,
                cx,
            ))
            .when(self.properties.is_empty(), |el| {
                el.child(note(
                    if self.loading {
                        self.tr("Загрузка…", "Loading…")
                    } else {
                        self.tr("Свойства не найдены", "No properties found")
                    },
                    t,
                ))
            })
            .child(
                col()
                    .id("properties")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll.handle)
                    .on_scroll_wheel(cx.listener(Self::wheel))
                    .children(
                        self.properties
                            .iter()
                            .enumerate()
                            .filter(|(_, (key, _))| key.to_lowercase().contains(&query))
                            .map(|(i, (key, input))| {
                                row()
                                    .flex_shrink_0()
                                    .child(div().w(px(320.)).child(key.clone()))
                                    .child(
                                        input_frame(("prop", i), input, None, false, t, true, cx)
                                            .flex_1(),
                                    )
                            }),
                    ),
            )
    }
    fn delete_view(&self, id: &str, t: Theme, cx: &Context<Self>) -> Div {
        let Some(s) = self.servers.iter().find(|s| s.id == id) else {
            return col();
        };
        card(t).max_w(px(620.)).w_full().gap_4()
 .child(heading(format!("{} «{}»?",self.tr("Удалить","Delete"),s.name),t))
 .child(note(self.tr("Все файлы сервера, включая миры и настройки, будут удалены без возможности восстановления.","All server files, worlds and settings will be permanently deleted."),t))
 .child(note(s.path.display().to_string(),t))
 .child(row().justify_end().child(self.cancel(cx)).when(s.running,|el|el.child(self.power(s,cx))).when(!s.running,|el|el.child(self.btn("confirm",self.tr("Удалить навсегда","Permanently delete"),Button::Danger,Act::Remove(id.into()),cx))))
    }
}
impl Render for Lodestone {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        self.scroll.advance(true, window);
        if matches!(self.page, Page::Console(_)) {
            self.tabs.advance(window);
        }

        let body = match &self.page {
            Page::Home => self.home(t, window, cx),
            Page::Console(id) => self.console_view(id, t, cx),
            Page::Properties(_) => self.properties_view(t, cx),
            page => {
                let panel = match page {
                    Page::Settings => self.settings_view(t, cx),
                    Page::Delete(id) => self.delete_view(id, t, cx),
                    _ => self.form(t, cx),
                };
                col().size_full().child(
                    col()
                        .size_full()
                        .items_center()
                        .id(if *page == Page::Settings {
                            "options"
                        } else {
                            "editor"
                        })
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll.handle)
                        .on_scroll_wheel(cx.listener(Self::wheel))
                        .child(panel.flex_shrink_0().pb_6()),
                )
            }
        };
        let terminal = matches!(self.page, Page::Console(_));
        let body = kit_ui::motion::entrance(
            body,
            ("page-entrance", self.page.section()),
            self.animate_page,
            kit_ui::motion::PAGE_ENTER,
            move |el, progress| {
                el.when(!terminal, |el| el.relative().top(px(6. * (1. - progress))))
                    .opacity(0.3 + 0.7 * progress)
            },
        );
        row()
            .size_full()
            .gap_0()
            .bg(rgb(t.surface))
            .font_family("Inter Kit UI")
            .text_color(rgb(t.ink))
            .text_size(px(14.))
            .on_action(|_: &TabNext, w, _| w.focus_next())
            .on_action(|_: &TabPrevious, w, _| w.focus_prev())
            .on_action(cx.listener(|this, _: &Escape, w, cx| this.act(Act::Go(Page::Home), w, cx)))
            .child(self.sidebar(t, cx))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap_0()
                    .when_some(self.error.clone(), |el, e| {
                        el.child(
                            row()
                                .px_6()
                                .py_2()
                                .bg(rgb(t.tone(Tone::Danger).1))
                                .child(div().flex_1().text_color(t.color(Tone::Danger)).child(e))
                                .child(self.btn("dismiss", "×", Button::Ghost, Act::Dismiss, cx)),
                        )
                    })
                    .child(div().flex_1().min_h_0().p_6().child(body)),
            )
    }
}
