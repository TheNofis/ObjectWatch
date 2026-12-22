use crate::{Session, preferences};
use gpui::{
    App, AppContext, AssetSource, Bounds, Context, QuitMode, Render, SharedString, TitlebarOptions,
    Window, WindowBounds, WindowOptions, px, size,
};
use gpui_component::Root;
use gpui_kit_assets::AllAssets;
use std::{borrow::Cow, cell::RefCell, rc::Rc};
use tn_core::{AppInfo, AppPaths, Preferences, Theme, ThemeMode, i18n::Catalog};
use tn_ui::{Translations, theme::apply_theme};

struct Assets(Option<Box<dyn AssetSource>>);
impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let Some(custom) = &self.0 else {
            return AllAssets.load(path);
        };
        match custom.load(path) {
            Ok(Some(data)) => Ok(Some(data)),
            Ok(None) => AllAssets.load(path),
            Err(error) => AllAssets.load(path).map_err(|_| error),
        }
    }
    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut files = AllAssets.list(path)?;
        if let Some(custom) = &self.0 {
            files.extend(custom.list(path)?);
            files.sort();
            files.dedup();
        }
        Ok(files)
    }
}

type CloseGuard = Box<dyn Fn(&mut Window, &mut App) -> bool>;
type WindowSetup = Box<dyn FnOnce(&mut WindowOptions, &mut App)>;

/// Готовые службы TNEngine для приложения с собственным циклом GPUI.
/// Создаётся методом [`Application::prepare`] до открытия окна.
#[must_use]
pub struct PreparedSession {
    session: Session,
    catalog: Catalog,
    #[cfg(feature = "updates")]
    updates: Option<crate::updates::Updates>,
}

impl PreparedSession {
    /// Подключает одну сессию к существующему приложению. Вызовите один раз
    /// в конструкторе главного окна после `gpui_component::init(cx)`.
    /// Владелец окна сохраняет свои ресурсы, Root и обработчики завершения.
    pub fn attach(self, window: &mut Window, cx: &mut App) -> gpui::Result<()> {
        if cx.try_global::<Session>().is_some() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "TNEngine is already initialized",
            )
            .into());
        }
        if cx.try_global::<gpui_component::Theme>().is_none() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "initialize gpui-component before TNEngine",
            )
            .into());
        }
        self.install(cx);
        bind_window(window, cx);
        #[cfg(feature = "updates")]
        crate::updates::start(cx);
        Ok(())
    }

    fn install(self, cx: &mut App) {
        gpui_component::set_locale(self.catalog.language());
        cx.set_global(Translations(self.catalog));
        cx.set_global(self.session);
        #[cfg(feature = "updates")]
        if let Some(updates) = self.updates {
            crate::updates::init(updates, cx);
        }
    }
}

fn bind_window(window: &mut Window, cx: &mut App) {
    apply_theme(preferences(cx).theme, window, cx);
    window
        .observe_window_appearance(|w, cx| {
            let theme = preferences(cx).theme;
            if theme.mode == ThemeMode::System {
                apply_theme(theme, w, cx);
            }
        })
        .detach();
    if let Some(notice) = cx.global::<Session>().notice {
        window.defer(cx, move |w, cx| notice.show(w, cx));
    }
}

/// Настройка стандартного окна. Приложение владеет своим корневым представлением.
pub struct Application {
    info: AppInfo,
    defaults: Preferences,
    resources: Vec<(&'static str, &'static str)>,
    assets: Assets,
    size: (f32, f32),
    minimum: (f32, f32),
    close: Option<CloseGuard>,
    setup: Option<WindowSetup>,
    quit: QuitMode,
    single_instance: bool,
    #[cfg(feature = "updates")]
    updates: Option<crate::updates::Updates>,
}

impl Application {
    /// Начальная конфигурация с системным режимом темы и языком ОС.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            info: AppInfo::new(name),
            defaults: Preferences::default(),
            resources: Vec::new(),
            assets: Assets(None),
            size: (1080., 720.),
            minimum: (640., 440.),
            close: None,
            setup: None,
            quit: QuitMode::LastWindowClosed,
            single_instance: false,
            #[cfg(feature = "updates")]
            updates: None,
        }
    }
    /// Постоянный идентификатор для каталогов и оконной системы.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.info.id = id.into();
        self
    }
    /// Версия приложения.
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.info.version = version.into();
        self
    }
    /// Включает обновления программы из её собственного репозитория GitHub.
    /// Требуется версия приложения из `env!("CARGO_PKG_VERSION")`.
    #[cfg(feature = "updates")]
    pub fn updates(mut self, config: crate::updates::Updates) -> Self {
        self.updates = Some(config);
        self
    }

    /// Тема первого запуска и сброса.
    pub fn theme(mut self, theme: Theme) -> Self {
        self.defaults.theme = theme;
        self
    }
    /// Полный набор начальных предпочтений.
    pub fn defaults(mut self, defaults: Preferences) -> Self {
        self.defaults = defaults;
        self
    }
    /// Добавляет ресурс Fluent, обычно через `include_str!`.
    pub fn locale(mut self, tag: &'static str, ftl: &'static str) -> Self {
        self.resources.push((tag, ftl));
        self
    }
    /// Ресурсы программы имеют приоритет над встроенными пиктограммами.
    pub fn assets(mut self, assets: impl AssetSource) -> Self {
        self.assets = Assets(Some(Box::new(assets)));
        self
    }
    /// Начальная ширина и высота в логических пикселях.
    pub fn size(mut self, w: f32, h: f32) -> Self {
        self.size = (w, h);
        self
    }
    /// Минимальная ширина и высота окна.
    pub fn min_size(mut self, w: f32, h: f32) -> Self {
        self.minimum = (w, h);
        self
    }
    /// Дополнительные параметры окна, включая собственную рамку.
    pub fn configure_window(
        mut self,
        f: impl FnOnce(&mut WindowOptions, &mut App) + 'static,
    ) -> Self {
        self.setup = Some(Box::new(f));
        self
    }
    /// Определяет поведение после закрытия последнего окна.
    pub fn quit_mode(mut self, mode: QuitMode) -> Self {
        self.quit = mode;
        self
    }
    /// Возврат false оставляет окно открытым при попытке его закрыть.
    pub fn on_close(mut self, guard: impl Fn(&mut Window, &mut App) -> bool + 'static) -> Self {
        self.close = Some(Box::new(guard));
        self
    }

    /// Разрешает только один сеанс с данным идентификатором в профиле.
    /// При занятой блокировке запуск вернёт ошибку `WouldBlock` до чтения настроек.
    pub fn single_instance(mut self) -> Self {
        self.single_instance = true;
        self
    }

    /// Готовит настройки, переводы и службы без запуска GPUI. Читает файлы.
    /// Параметры создания окна, ресурсы и завершение настраивает само приложение.
    pub fn prepare(mut self) -> gpui::Result<PreparedSession> {
        let paths = AppPaths::for_app(&self.info)?;
        self.prepare_at(paths)
    }

    fn prepare_at(&mut self, paths: AppPaths) -> gpui::Result<PreparedSession> {
        #[cfg(feature = "updates")]
        if let Some(updates) = &self.updates {
            updates.validate(&self.info)?;
        }
        let instance = if self.single_instance {
            std::fs::create_dir_all(&paths.config)?;
            let file = std::fs::File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(paths.config.join("tn-instance.lock"))?;
            file.try_lock().map_err(std::io::Error::from)?;
            Some(file)
        } else {
            None
        };
        // Запоминаем путь до фоновой замены программы. При ошибке сам
        // автозапуск повторит запрос, когда пользователь откроет настройки.
        #[cfg(feature = "desktop")]
        let _ = crate::desktop::launch_path();
        let mut catalog = Catalog::new(&self.resources)?;
        let mut session = Session::load(self.info.clone(), paths, self.defaults.clone());
        session.instance = instance;
        catalog.select(session.preferences.language.as_deref());
        Ok(PreparedSession {
            session,
            catalog,
            #[cfg(feature = "updates")]
            updates: self.updates.take(),
        })
    }

    /// Запускает цикл событий и возвращает ошибку при сбое инициализации окна.
    pub fn run<V: Render + 'static>(
        mut self,
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    ) -> gpui::Result<()> {
        tn_core::init_logging();
        let paths = AppPaths::for_app(&self.info)?;
        let prepared = self.prepare_at(paths)?;
        let error = Rc::new(RefCell::new(None));
        let result = error.clone();
        gpui_platform::application()
            .with_assets(self.assets)
            .with_quit_mode(self.quit)
            .run(move |cx| {
                cx.set_app_identity(&self.info.id, &self.info.name);
                gpui_component::init(cx);
                prepared.install(cx);
                let (w, h) = self.size;
                let (min_w, min_h) = self.minimum;
                let bounds = Bounds::centered(None, size(px(w.max(min_w)), px(h.max(min_h))), cx);
                let mut options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(min_w), px(min_h))),
                    titlebar: Some(TitlebarOptions {
                        title: Some(self.info.name.into()),
                        ..Default::default()
                    }),
                    app_id: Some(self.info.id),
                    ..Default::default()
                };
                if let Some(setup) = self.setup {
                    setup(&mut options, cx)
                }
                let open = cx.open_window(options, move |window, cx| {
                    bind_window(window, cx);
                    if let Some(guard) = self.close {
                        window.on_window_should_close(cx, guard)
                    }
                    let view = cx.new(|cx| build(window, cx));
                    cx.new(|cx| Root::new(view, window, cx))
                });
                cx.spawn(async move |cx| match open.await {
                    Ok(_) => {
                        #[cfg(feature = "updates")]
                        cx.update(crate::updates::start);
                    }
                    Err(err) => {
                        *error.borrow_mut() = Some(err);
                        cx.update(|cx| cx.quit());
                    }
                })
                .detach();
                cx.activate(true);
            });
        if let Some(err) = result.borrow_mut().take() {
            return Err(err);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn application_assets_do_not_remove_icons() {
        let assets = Assets(Some(Box::new(())));
        assert!(assets.load("icons/search.svg").unwrap().is_some());
        assert!(assets.load("unknown.tn").is_err());
    }
}

#[cfg(test)]
mod session_tests {
    use super::*;
    fn paths(tmp: &tempfile::TempDir) -> AppPaths {
        AppPaths {
            config: tmp.path().join("config"),
            data: tmp.path().join("data"),
            logs: tmp.path().join("logs"),
            cache: tmp.path().join("cache"),
        }
    }

    #[test]
    fn exclusive_instance_lock_lasts_until_session_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let prepare = || {
            Application::new("One")
                .single_instance()
                .prepare_at(paths(&tmp))
        };
        let first = prepare().unwrap();
        let error = prepare()
            .err()
            .unwrap()
            .downcast::<std::io::Error>()
            .unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        drop(first);
        drop(prepare().unwrap());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn existing_window_loads_one_session_and_flushes_on_exit() {
        use tn_core::SettingsStore;
        let tmp = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(paths(&tmp).config);
        let mut builder = Application::new("Embedded")
            .defaults(Preferences {
                language: Some("ru".into()),
                ..Default::default()
            })
            .theme(Theme::new().mode(ThemeMode::Dark));
        let session = builder.prepare_at(paths(&tmp)).unwrap();
        let duplicate = builder.prepare_at(paths(&tmp)).unwrap();
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .with_assets(AllAssets)
            .run(move |cx| {
                gpui_component::init(cx);
                let open = cx.open_window(Default::default(), move |w, cx| {
                    session.attach(w, cx).unwrap();
                    assert!(tn_ui::tokens(cx).dark);
                    assert_eq!(tn_ui::tr(cx, "tn-settings").as_ref(), "Настройки");
                    crate::update_preferences(w, cx, |p| p.theme.font_size = 19);
                    assert!(duplicate.attach(w, cx).is_err());
                    assert_eq!(preferences(cx).theme.font_size, 19);
                    cx.new(|_| Host)
                });
                cx.spawn(async move |cx| {
                    open.await.unwrap();
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        assert_eq!(
            store
                .load(&Preferences::default())
                .unwrap()
                .preferences
                .theme
                .font_size,
            19
        );
    }

    #[cfg(target_os = "linux")]
    struct Host;
    #[cfg(target_os = "linux")]
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
            gpui::div()
        }
    }
}
