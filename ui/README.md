# kit-ui

Компоненты GPUI можно использовать без окна каталога, его команд, профилей и глобального аллокатора. Состояние приложения и обработчики событий остаются у вызывающего кода.

## Подключение

Пример для соседних репозиториев приложения и `ui-kit`. Добавьте зависимость в манифест приложения. Патчи и профиль укажите в корневом `Cargo.toml` рабочей области. Пути отсчитываются от соответствующего манифеста.

```toml
[dependencies]
kit-ui = { path = "../ui-kit/gpui/ui" }

[patch.crates-io]
gpui = { path = "../ui-kit/gpui/vendor/gpui" }
taffy = { path = "../ui-kit/gpui/vendor/taffy" }

[profile.dev.package.gpui]
opt-level = 2
```

Cargo применяет патчи только из корневого манифеста. Локальная версия GPUI содержит расширения для анимаций и размытия. Сохраните рядом с `ui` папку `assets` со шрифтами, палитрами, аватарами и лицензиями. Для доступа к типам той же версии GPUI используйте `kit_ui::gpui`.

## Карточка с кнопкой

```rust,no_run
use kit_ui::{
    gpui::{Div, div, prelude::*},
    theme::{Palette, Theme, Tone},
    widgets::{Button, badge, button, card, heading},
};

fn status_panel(dark: bool, motion: bool) -> Div {
    let theme = Theme::new(&Palette::default(), dark);
    card(theme)
        .child(heading("Синхронизация", theme))
        .child(badge("Готово", Some(Tone::Success), theme))
        .child(
            button("refresh", div().child("Обновить"), Button::Primary, theme, motion)
                .press_effect()
                .tab_index(0)
                .cursor_pointer()
                .on_click(|_, _, _| println!("Запрошено обновление")),
        )
}
```

Назначайте интерактивным элементам стабильные идентификаторы внутри родителя. Для полей ввода и колорпикера один раз вызовите `kit_ui::input::bind_keys(cx)` при запуске приложения. Создавайте сущности `Input` и `ColorPicker` один раз и храните в состоянии представления. Пример регистрации шрифтов есть в `gpui/src/main.rs`.

## Состав

По умолчанию доступны `theme`, `widgets`, `input`, `color_picker`, `feedback` и `motion`. Остальные модули включаются независимо через `features`, например `features = ["icons", "charts"]`.

| Флаг | Что подключается |
| --- | --- |
| `icons` | Загрузка и поиск Font Awesome, вывод символов с текстовой заменой |
| `art` | Аватары, предпросмотр, экспорт SVG и PNG |
| `charts` | Декартовы и радиальные графики, данные и кэш растров. Храните `ChartRasters` между кадрами |
| `console` | Терминал, PTY и шрифты `console::TERMINAL_FONTS` |

Каталог включает все четыре модуля. Из папки `gpui` выполните `cargo check -p kit-ui --no-default-features` для проверки базовой библиотеки и `cargo test --workspace` для проверки всего проекта.
