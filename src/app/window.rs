//! A janela de gerenciamento, aberta pelo ícone da bandeja.
//!
//! Esquerda: a lista de instâncias com o estado. Direita: a instância
//! selecionada (ações, containers, logs) ou o formulário de criação. Embaixo:
//! o console, recolhido numa faixa de status até algo acontecer.

use std::rc::Rc;

use eframe::egui::{
    self, Align, Color32, Layout, RichText, Sense, Stroke, StrokeKind, Ui, ViewportCommand,
};
use srv_local::manager::{Health, Status};
use srv_local::manifest::{Hook, RouteAccess};
use srv_local::scaffold::NewInstance;

use super::Shell;
use super::backend::{Job, LineKind, Secret};
use super::icon::{self, Led};
use super::theme::{
    self, ACCENT, ACCENT_DARK, BG, DANGER, INK, INK_DIM, LINE, LINE_DARK, OK, PANEL, PAPER, RAISED,
    WARN,
};

/// Abre a janela e só volta quando ela fecha. `true` se o usuário pediu para sair.
pub fn run(shell: &Rc<Shell>) -> eframe::Result<()> {
    open(shell, None)
}

/// Pedido de snapshot: onde salvar e o que mostrar.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub path: std::path::PathBuf,
    pub select: Option<String>,
    /// `new` (formulário de criação), `cloudflare` ou vazio (ficha).
    pub view: String,
}

pub fn open(shell: &Rc<Shell>, snapshot: Option<Snapshot>) -> eframe::Result<()> {
    let size = 64;
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("srv-local")
        .with_app_id("srv-local")
        .with_inner_size([1040.0, 680.0])
        .with_min_inner_size([780.0, 480.0])
        .with_icon(egui::IconData {
            rgba: icon::render(Led::Ok, size),
            width: size,
            height: size,
        });
    if snapshot.is_some() {
        // Fora da tela: renderiza sem aparecer para quem está usando o PC.
        viewport = viewport
            .with_position([-4000.0, -4000.0])
            .with_taskbar(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let shell = shell.clone();
    eframe::run_native(
        "srv-local",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            shell.backend.waker.set_egui(Some(cc.egui_ctx.clone()));
            shell.backend.state().window_open = true;
            let mut window = Window::new(shell);
            if let Some(snap) = snapshot {
                window.selected = snap.select.clone();
                if snap.view == "settings" || snap.view == "cloudflare" {
                    window.view = View::Settings;
                    window.root_input = window
                        .shell
                        .backend
                        .state()
                        .root
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                }
                if snap.view == "new" {
                    window.view = View::New;
                    window.form = NewForm {
                        name: "blog".into(),
                        description: "Meu blog".into(),
                        image: "nginx:alpine".into(),
                        port: "80".into(),
                        subdomain: "blog".into(),
                        enabled: true,
                    };
                }
                window.console_open = std::env::var_os("SRV_LOCAL_SNAPSHOT_CONSOLE").is_some();
                window.snapshot = Some((snap, 0));
            }
            Ok(Box::new(window))
        }),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum View {
    Instance,
    Logs,
    New,
    Settings,
}

#[derive(Default)]
struct NewForm {
    name: String,
    description: String,
    image: String,
    port: String,
    subdomain: String,
    enabled: bool,
}

struct Window {
    shell: Rc<Shell>,
    selected: Option<String>,
    view: View,
    form: NewForm,
    form_error: Option<String>,
    confirm_remove: Option<(String, bool)>,
    root_input: String,
    /// Token da Cloudflare sendo digitado; limpo ao enviar.
    cf_token: String,
    /// Mostra o token em claro no campo.
    cf_show: bool,
    /// Já pediu a lista de zonas nesta conexão.
    zones_requested: bool,
    /// Console aberto (o padrão é recolhido na faixa de status).
    console_open: bool,
    /// Quantas linhas do console já foram vistas, para abrir sozinho.
    seen_console: usize,
    /// Modo snapshot e quantos quadros já foram desenhados.
    snapshot: Option<(Snapshot, u32)>,
    snapshot_done: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Window {
    fn new(shell: Rc<Shell>) -> Self {
        Self {
            shell,
            selected: None,
            view: View::Instance,
            form: NewForm {
                enabled: true,
                ..NewForm::default()
            },
            form_error: None,
            confirm_remove: None,
            root_input: String::new(),
            cf_token: String::new(),
            cf_show: false,
            zones_requested: false,
            console_open: false,
            seen_console: 0,
            snapshot: None,
            snapshot_done: Default::default(),
        }
    }

    fn submit(&self, job: Job) {
        self.shell.backend.submit(job);
    }

    /// Abre Configurações com a pasta de instâncias atual no campo.
    fn go_settings(&mut self) {
        if self.view == View::Settings {
            return;
        }
        self.view = View::Settings;
        self.form_error = None;
        self.confirm_remove = None;
        self.root_input = self
            .shell
            .backend
            .state()
            .root
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.shell.backend.waker.set_egui(None);
        self.shell.backend.state().window_open = false;
    }
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Comandos da bandeja enquanto a janela está aberta.
        for cmd in self.shell.drain() {
            match cmd {
                super::Flow::Open => {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                super::Flow::Quit => {
                    self.shell.quit.set(true);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                super::Flow::Continue => {}
            }
        }
        self.shell.update_tray();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Selecionar a instância recém-criada.
        if let Some(created) = self.shell.backend.state().created.take() {
            self.selected = Some(created);
            self.view = View::Instance;
        }

        // O console abre sozinho quando um trabalho começa ou alguma linha falha.
        {
            let s = self.shell.backend.state();
            let len = s.console.len();
            if len < self.seen_console {
                self.seen_console = 0;
            }
            if len > self.seen_console || self.snapshot.is_some() {
                let opens = s
                    .console
                    .iter()
                    .skip(self.seen_console)
                    .any(|line| matches!(line.kind, LineKind::Step | LineKind::Error));
                self.seen_console = len;
                if opens {
                    self.console_open = true;
                }
            }
        }

        egui::Panel::top("header")
            .exact_size(54.0)
            .frame(strip_frame())
            .show(ui, |ui| self.header(ui));
        if self.console_open {
            egui::Panel::bottom("console-open")
                .exact_size(230.0)
                .frame(strip_frame())
                .show(ui, |ui| self.console(ui));
        } else {
            egui::Panel::bottom("console-closed")
                .exact_size(48.0)
                .frame(strip_frame())
                .show(ui, |ui| self.console(ui));
        }
        egui::Panel::left("rack")
            .resizable(true)
            .default_size(344.0)
            .min_size(300.0)
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ui, |ui| self.rack(ui));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(28, 20)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_max_width(ui.available_width().min(840.0));
                        match self.view {
                            View::New => self.new_form(ui),
                            View::Logs => self.logs(ui),
                            View::Settings => self.settings(ui),
                            View::Instance => self.detail(ui),
                        }
                    });
            });

        if let Some((snap, frames)) = &mut self.snapshot {
            *frames += 1;
            let loaded = self.shell.backend.state().last_refresh.is_some();
            if loaded && *frames == 20 {
                let path = snap.path.clone();
                let done = self.snapshot_done.clone();
                let waker = ctx.clone();
                ctx.request_screenshot(move |image| {
                    if let Err(err) = super::snapshot::save_png(&path, &image) {
                        eprintln!("erro salvando snapshot: {err:#}");
                    }
                    done.store(true, std::sync::atomic::Ordering::SeqCst);
                    waker.request_repaint();
                });
            }
            if self.snapshot_done.load(std::sync::atomic::Ordering::SeqCst) {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            ctx.request_repaint();
        }

        // LEDs piscando enquanto algo está subindo ou trabalhando.
        let s = self.shell.backend.state();
        if s.busy.is_some() || s.statuses.iter().any(|st| st.health == Health::Starting) {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
}

fn strip_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, LINE))
        .inner_margin(egui::Margin::symmetric(18, 8))
}

// ---------------------------------------------------------------- cabeçalho

impl Window {
    fn header(&mut self, ui: &mut Ui) {
        let s = self.shell.backend.state();
        let time = ui.input(|i| i.time);
        let mut install_update = false;
        let mut open_settings = false;
        ui.horizontal_centered(|ui| {
            ui.label(
                RichText::new("SRV-LOCAL")
                    .font(theme::title(22.0))
                    .color(INK),
            );
            ui.label(
                RichText::new(format!("v{}", srv_local::VERSION))
                    .font(theme::mono(11.0))
                    .color(INK_DIM),
            );
            // Versão nova: etiqueta cheia de acento, como um selo de aviso.
            if let Some(version) = s.app_update.available() {
                install_update = ui
                    .add(
                        egui::Label::new(
                            RichText::new(format!(" ▲ {version} · ATUALIZAR "))
                                .font(theme::strong(11.0))
                                .color(PAPER)
                                .background_color(ACCENT),
                        )
                        .sense(Sense::click()),
                    )
                    .on_hover_text("Baixa a versão nova e reabre o app. Os containers continuam.")
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked();
            }
            divider(ui);
            match &s.domain {
                Some(domain) => {
                    caption(ui, "DOMÍNIO");
                    ui.label(RichText::new(domain).font(theme::mono(12.5)).color(INK));
                }
                None => {
                    // Sem domínio nada é publicado: o cabeçalho chama a atenção.
                    led_dot(ui, DANGER, false, time);
                    let clicked = ui
                        .add(
                            egui::Label::new(
                                RichText::new("DOMÍNIO · ESCOLHER")
                                    .font(theme::strong(12.0))
                                    .color(DANGER),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_text("Nenhum domínio escolhido: o túnel não sobe.")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked();
                    if clicked {
                        open_settings = true;
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if flat_button(ui, "CONFIGURAÇÕES", Tone::Secondary).clicked() {
                    open_settings = true;
                }
                divider(ui);
                let (led, label, label_color) = match s.engine {
                    Some(true) => (OK, "DOCKER", INK),
                    Some(false) => (DANGER, "DOCKER PARADO", DANGER),
                    None => (INK_DIM, "DOCKER …", INK_DIM),
                };
                ui.label(
                    RichText::new(label)
                        .font(theme::strong(12.0))
                        .color(label_color),
                );
                led_dot(ui, led, false, time);
                divider(ui);
                let (cf_led, cf_label, cf_color) = if s.cloudflare {
                    (OK, "CLOUDFLARE", INK)
                } else {
                    (INK_DIM, "CLOUDFLARE SEM TOKEN", INK_DIM)
                };
                ui.label(
                    RichText::new(cf_label)
                        .font(theme::strong(12.0))
                        .color(cf_color),
                );
                led_dot(ui, cf_led, false, time);
                if let Some(busy) = &s.busy {
                    divider(ui);
                    let queued = if s.queued > 0 {
                        format!("  +{} na fila", s.queued)
                    } else {
                        String::new()
                    };
                    ui.label(
                        RichText::new(format!("{}{queued}", busy.to_uppercase()))
                            .font(theme::strong(12.0))
                            .color(WARN),
                    );
                    led_dot(ui, WARN, true, time);
                }
            });
        });
        drop(s);
        if install_update {
            self.shell.backend.submit(Job::InstallAppUpdate);
        }
        if open_settings {
            self.go_settings();
        }
    }

    // ---------------------------------------------------------------- console

    fn console(&mut self, ui: &mut Ui) {
        let (len, latest) = {
            let s = self.shell.backend.state();
            (
                s.console.len(),
                s.console
                    .back()
                    .map(|line| (line.text.clone(), line_color(line.kind))),
            )
        };
        if !self.console_open {
            ui.horizontal_centered(|ui| {
                caption(ui, "CONSOLE");
                if let Some((text, color)) = &latest {
                    let one_line = text.lines().next().unwrap_or(text);
                    ui.add(
                        egui::Label::new(
                            RichText::new(one_line)
                                .font(theme::mono(12.0))
                                .color(*color),
                        )
                        .truncate(),
                    );
                } else {
                    ui.label(
                        RichText::new("nada ainda")
                            .font(theme::mono(12.0))
                            .color(INK_DIM),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if flat_button(ui, "ABRIR", Tone::Secondary).clicked() {
                        self.console_open = true;
                    }
                });
            });
            return;
        }
        ui.horizontal(|ui| {
            caption(ui, "CONSOLE");
            ui.label(
                RichText::new(format!("{len:02} linhas"))
                    .font(theme::mono(11.0))
                    .color(INK_DIM),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if flat_button(ui, "FECHAR", Tone::Secondary).clicked() {
                    self.console_open = false;
                }
                if flat_button(ui, "ABRIR LOG", Tone::Secondary).clicked()
                    && let Ok(path) = srv_local::journal::path()
                {
                    let _ = open::that_detached(path);
                }
            });
        });
        rule_dark(ui);
        let s = self.shell.backend.state();
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if s.console.is_empty() {
                    ui.label(
                        RichText::new("— nada ainda —")
                            .font(theme::mono(12.0))
                            .color(INK_DIM),
                    );
                }
                for line in &s.console {
                    ui.horizontal_top(|ui| {
                        ui.label(
                            RichText::new(line.at.format("%H:%M:%S").to_string())
                                .font(theme::mono(11.5))
                                .color(INK_DIM),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(&line.text)
                                    .font(theme::mono(12.0))
                                    .color(line_color(line.kind)),
                            )
                            .wrap(),
                        );
                    });
                }
            });
    }

    // ---------------------------------------------------------------- rack

    fn rack(&mut self, ui: &mut Ui) {
        let s = self.shell.backend.state();
        let time = ui.input(|i| i.time);
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            caption(ui, &format!("INSTÂNCIAS · {:02}", s.statuses.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(16.0);
                if flat_button(ui, "+ NOVA", Tone::Primary).clicked() {
                    self.view = View::New;
                    self.form_error = None;
                }
            });
        });
        ui.add_space(10.0);
        rule_dark(ui);

        if let Some(err) = &s.root_error {
            let err = err.clone();
            drop(s);
            self.root_setup(ui, &err);
            return;
        }

        let mut clicked = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for st in &s.statuses {
                    let selected = self.selected.as_deref() == Some(st.instance.name.as_str())
                        && self.view != View::New;
                    let domain = s.domain.as_deref();
                    if rack_row(ui, st, selected, domain, time).clicked() {
                        clicked = Some(st.instance.name.clone());
                    }
                }
                for (path, problem) in &s.problems {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(18.0);
                        ui.label(
                            RichText::new(format!(
                                "erro · {}: {problem}",
                                path.file_name().unwrap_or_default().to_string_lossy()
                            ))
                            .font(theme::sans(12.5))
                            .color(DANGER),
                        );
                    });
                }
            });
        if let Some(name) = clicked {
            self.selected = Some(name);
            self.view = View::Instance;
            self.confirm_remove = None;
        }
    }

    fn root_setup(&mut self, ui: &mut Ui, err: &str) {
        ui.add_space(12.0);
        ui.indent("root", |ui| {
            ui.label(
                RichText::new("SEM PASTA DE INSTÂNCIAS")
                    .font(theme::title(22.0))
                    .color(DANGER),
            );
            ui.add(
                egui::Label::new(RichText::new(err).font(theme::sans(13.5)).color(INK_DIM)).wrap(),
            );
            ui.add_space(10.0);
            if flat_button(ui, "ABRIR CONFIGURAÇÕES", Tone::Primary).clicked() {
                self.go_settings();
            }
        });
    }

    // ---------------------------------------------------------------- detalhe

    fn detail(&mut self, ui: &mut Ui) {
        let (status, domain, busy) = {
            let s = self.shell.backend.state();
            (
                self.selected
                    .as_ref()
                    .and_then(|n| s.statuses.iter().find(|st| &st.instance.name == n).cloned())
                    .or_else(|| s.statuses.first().cloned()),
                s.domain.clone(),
                s.busy.is_some(),
            )
        };
        let Some(st) = status else {
            ui.label(
                RichText::new("Nenhuma instância.")
                    .font(theme::sans(14.0))
                    .color(INK_DIM),
            );
            return;
        };
        let name = st.instance.name.clone();
        let mf = &st.instance.manifest;

        ui.horizontal(|ui| {
            ui.label(RichText::new(&name).font(theme::title(34.0)).color(INK));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_badge(ui, st.health);
            });
        });
        if !mf.description.is_empty() {
            ui.label(
                RichText::new(&mf.description)
                    .font(theme::sans(15.0))
                    .color(INK_DIM),
            );
        }
        ui.add_space(14.0);
        rule_dark(ui);
        ui.add_space(12.0);

        // Ficha técnica.
        egui::Grid::new("ficha")
            .num_columns(2)
            .spacing([24.0, 9.0])
            .show(ui, |ui| {
                caption(ui, "TIPO");
                ui.label(
                    RichText::new(if st.instance.is_gateway() {
                        "gateway"
                    } else {
                        "app"
                    })
                    .font(theme::strong(14.0))
                    .color(INK),
                );
                ui.end_row();
                caption(ui, "BOOT");
                ui.label(if mf.enabled {
                    RichText::new("ligada — sobe no login")
                        .font(theme::strong(13.5))
                        .color(OK)
                } else {
                    RichText::new("desligada")
                        .font(theme::sans(14.0))
                        .color(INK_DIM)
                });
                ui.end_row();
                caption(ui, "ORDEM");
                ui.label(
                    RichText::new(mf.order.to_string())
                        .font(theme::mono(12.5))
                        .color(INK),
                );
                ui.end_row();
                caption(ui, "ROTA");
                match (&mf.route, &domain) {
                    (Some(route), Some(domain)) => {
                        let url = format!("https://{}.{domain}", route.subdomain);
                        ui.horizontal(|ui| {
                            // O eframe aqui não liga o recurso `links`, então
                            // `hyperlink_to` não abriria nada.
                            if ui
                                .link(RichText::new(&url).font(theme::mono(12.5)).color(ACCENT))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                let _ = open::that_detached(&url);
                            }
                            ui.label(
                                RichText::new(format!("→ {}", route.upstream))
                                    .font(theme::mono(12.0))
                                    .color(INK_DIM),
                            );
                        });
                    }
                    (Some(_), None) => {
                        ui.label(
                            RichText::new("sem domínio: não publicada")
                                .font(theme::strong(13.5))
                                .color(DANGER),
                        );
                    }
                    (None, domain) => {
                        let text = match (st.instance.is_gateway(), domain) {
                            (true, Some(d)) => format!("*.{d}"),
                            (true, None) => "sem domínio: o túnel não sobe".into(),
                            (false, _) => "interna (sem subdomínio)".into(),
                        };
                        let color = if st.instance.is_gateway() && domain.is_none() {
                            DANGER
                        } else {
                            INK_DIM
                        };
                        ui.label(RichText::new(text).font(theme::sans(14.0)).color(color));
                    }
                }
                ui.end_row();
                if let Some(access) = mf.route.as_ref().and_then(|r| r.access.as_ref()) {
                    caption(ui, "ACESSO");
                    ui.add(
                        egui::Label::new(
                            RichText::new(access_summary(access))
                                .font(theme::sans(13.5))
                                .color(INK_DIM),
                        )
                        .wrap(),
                    );
                    ui.end_row();
                }
                caption(ui, "PASTA");
                if ui
                    .link(
                        RichText::new(st.instance.dir.display().to_string())
                            .font(theme::mono(12.0))
                            .color(INK),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    let _ = open::that_detached(&st.instance.dir);
                }
                ui.end_row();
            });

        let hook_list: Vec<_> = mf.hooks.entries().collect();
        if !hook_list.is_empty() {
            ui.add_space(16.0);
            caption(ui, &format!("HOOKS · {:02}", hook_list.len()));
            ui.add_space(6.0);
            egui::Grid::new("hooks")
                .num_columns(2)
                .spacing([18.0, 5.0])
                .show(ui, |ui| {
                    for (event, hook) in &hook_list {
                        ui.label(
                            RichText::new(event.name())
                                .font(theme::mono(11.5))
                                .color(ACCENT),
                        );
                        let mut text = hook_text(hook);
                        if let Some(cwd) = hook.cwd() {
                            text.push_str(&format!("  · cwd {cwd}"));
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(text).font(theme::mono(12.0)).color(INK),
                            )
                            .wrap(),
                        );
                        ui.end_row();
                    }
                });
        }

        ui.add_space(18.0);
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                let down = matches!(st.health, Health::Down | Health::Unknown);
                if down {
                    let tone = if mf.enabled {
                        Tone::Primary
                    } else {
                        Tone::Secondary
                    };
                    if flat_button(ui, "► SUBIR", tone).clicked() {
                        self.submit(Job::Up(name.clone()));
                    }
                } else if flat_button(ui, "■ PARAR", Tone::Secondary).clicked() {
                    self.submit(Job::Down(name.clone()));
                }
                if flat_button(ui, "REINICIAR", Tone::Secondary).clicked() {
                    self.submit(Job::Restart(name.clone()));
                }
                if flat_button(ui, "↓ ATUALIZAR", Tone::Secondary)
                    .on_hover_text("docker compose pull + up")
                    .clicked()
                {
                    self.submit(Job::Update(name.clone()));
                }
                if flat_button(ui, "LOGS", Tone::Secondary).clicked() {
                    self.view = View::Logs;
                    self.submit(Job::Logs(name.clone()));
                }
                if flat_button(ui, ".ENV", Tone::Secondary).clicked() {
                    let env = st.instance.env_file();
                    if !env.exists() {
                        let _ = std::fs::write(&env, "");
                    }
                    let _ = open::that_detached(env);
                }
                if !st.instance.is_gateway() {
                    let (label, tone) = if mf.enabled {
                        ("DESLIGAR", Tone::Secondary)
                    } else {
                        ("LIGAR", Tone::Primary)
                    };
                    if flat_button(ui, label, tone)
                        .on_hover_text("liga/desliga do boot e do gateway")
                        .clicked()
                    {
                        self.submit(Job::SetEnabled(name.clone(), !mf.enabled));
                    }
                }
            });
            if !st.instance.is_gateway() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if flat_button(ui, "REMOVER", Tone::Danger).clicked() {
                            self.confirm_remove = Some((name.clone(), false));
                        }
                        ui.label(
                            RichText::new("remove a instância e move a pasta para _removidas/")
                                .font(theme::sans(12.0))
                                .color(INK_DIM),
                        );
                    });
                });
            }
        });

        if let Some((target, volumes)) = &mut self.confirm_remove
            && *target == name
        {
            ui.add_space(12.0);
            let mut go = false;
            let mut cancel = false;
            egui::Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.0, DANGER))
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("REMOVER {name}?"))
                            .font(theme::title(20.0))
                            .color(DANGER),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Para os containers e move a pasta para _removidas/, na pasta de instâncias. Nada é apagado do disco.",
                            )
                            .font(theme::sans(13.5))
                            .color(INK),
                        )
                        .wrap(),
                    );
                    ui.add_space(4.0);
                    ui.checkbox(volumes, "apagar também os volumes do Docker (dados)");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        go = flat_button(ui, "CONFIRMAR", Tone::Danger).clicked();
                        cancel = flat_button(ui, "CANCELAR", Tone::Secondary).clicked();
                    });
                });
            if go {
                let volumes = *volumes;
                self.submit(Job::Remove {
                    name: name.clone(),
                    volumes,
                });
                self.confirm_remove = None;
                self.selected = None;
            } else if cancel {
                self.confirm_remove = None;
            }
        }

        ui.add_space(20.0);
        caption(ui, &format!("CONTAINERS · {:02}", st.containers.len()));
        ui.add_space(6.0);
        rule(ui);
        if st.containers.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new("nenhum container")
                    .font(theme::sans(13.5))
                    .color(INK_DIM),
            );
        }
        let time = ui.input(|i| i.time);
        egui::Grid::new("containers")
            .num_columns(4)
            .spacing([18.0, 8.0])
            .striped(false)
            .show(ui, |ui| {
                for c in &st.containers {
                    let (color, blink) = match (c.state.as_str(), c.health.as_str()) {
                        ("running", "unhealthy") | ("restarting", _) | ("dead", _) => {
                            (DANGER, false)
                        }
                        ("running", "starting") => (WARN, true),
                        ("running", _) => (OK, false),
                        _ => (INK_DIM, false),
                    };
                    ui.horizontal(|ui| {
                        led_dot(ui, color, blink, time);
                        ui.label(
                            RichText::new(&c.service)
                                .font(theme::strong(14.0))
                                .color(INK),
                        );
                    });
                    ui.label(RichText::new(&c.state).font(theme::mono(12.0)).color(color));
                    ui.label(
                        RichText::new(if c.health.is_empty() {
                            "—"
                        } else {
                            &c.health
                        })
                        .font(theme::mono(11.5))
                        .color(INK_DIM),
                    );
                    ui.label(
                        RichText::new(&c.status)
                            .font(theme::sans(13.0))
                            .color(INK_DIM),
                    );
                    ui.end_row();
                }
            });
    }

    // ---------------------------------------------------------------- logs

    fn logs(&mut self, ui: &mut Ui) {
        let name = self.selected.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("LOGS · {name}"))
                    .font(theme::title(32.0))
                    .color(INK),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if flat_button(ui, "← VOLTAR", Tone::Secondary).clicked() {
                    self.view = View::Instance;
                }
                if flat_button(ui, "ATUALIZAR", Tone::Primary).clicked() {
                    self.submit(Job::Logs(name.clone()));
                }
            });
        });
        ui.add_space(10.0);
        rule_dark(ui);
        let s = self.shell.backend.state();
        match s.logs.as_ref().filter(|l| l.instance == name) {
            None => {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("buscando…")
                        .font(theme::sans(14.0))
                        .color(INK_DIM),
                );
            }
            Some(logs) => {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "últimas 400 linhas · {}",
                        logs.fetched.format("%H:%M:%S")
                    ))
                    .font(theme::mono(11.0))
                    .color(INK_DIM),
                );
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0, LINE))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        egui::ScrollArea::both()
                            .stick_to_bottom(true)
                            .auto_shrink([false, false])
                            .max_height(ui.available_height().max(120.0) - 4.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&logs.text)
                                            .font(theme::mono(12.0))
                                            .color(INK),
                                    )
                                    .extend(),
                                );
                            });
                    });
            }
        }
    }

    // ---------------------------------------------------------------- nova

    fn new_form(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new("NOVA INSTÂNCIA")
                .font(theme::title(32.0))
                .color(INK),
        );
        ui.label(
            RichText::new(
                "Cria a pasta com compose.yaml, srv.toml e .env. Depois é só editar à vontade.",
            )
            .font(theme::sans(14.5))
            .color(INK_DIM),
        );
        ui.add_space(12.0);
        rule_dark(ui);
        ui.add_space(12.0);
        let domain = self
            .shell
            .backend
            .state()
            .domain
            .clone()
            .unwrap_or_else(|| "(sem domínio)".into());
        let f = &mut self.form;
        egui::Grid::new("nova")
            .num_columns(2)
            .spacing([18.0, 10.0])
            .show(ui, |ui| {
                caption(ui, "NOME");
                field(ui, &mut f.name, "blog");
                ui.end_row();
                caption(ui, "DESCRIÇÃO");
                field(ui, &mut f.description, "Meu blog");
                ui.end_row();
                caption(ui, "IMAGEM");
                field(ui, &mut f.image, "ghcr.io/eu/app:latest");
                ui.end_row();
                caption(ui, "PORTA");
                field(ui, &mut f.port, "8080 (dentro do container)");
                ui.end_row();
                caption(ui, "SUBDOMÍNIO");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut f.subdomain)
                            .font(theme::sans(14.5))
                            .hint_text("vazio = não publica")
                            .desired_width(220.0),
                    );
                    ui.label(
                        RichText::new(format!(".{domain}"))
                            .font(theme::mono(12.5))
                            .color(INK_DIM),
                    );
                });
                ui.end_row();
                caption(ui, "BOOT");
                ui.checkbox(&mut f.enabled, "ligada: sobe agora e no login");
                ui.end_row();
            });
        if let Some(err) = &self.form_error {
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!("erro · {err}"))
                    .font(theme::sans(13.5))
                    .color(DANGER),
            );
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if flat_button(ui, "CRIAR", Tone::Primary).clicked() {
                match self.form_spec() {
                    Ok(spec) => {
                        self.submit(Job::Create(spec));
                        self.form = NewForm {
                            enabled: true,
                            ..NewForm::default()
                        };
                        self.form_error = None;
                        self.view = View::Instance;
                    }
                    Err(err) => self.form_error = Some(err),
                }
            }
            if flat_button(ui, "CANCELAR", Tone::Secondary).clicked() {
                self.view = View::Instance;
                self.form_error = None;
            }
        });
    }

    // ---------------------------------------------------------------- configurações

    fn settings(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new("CONFIGURAÇÕES")
                .font(theme::title(32.0))
                .color(INK),
        );
        ui.add(
            egui::Label::new(
                RichText::new(
                    "O que muda neste computador e na sua conta: a pasta de instâncias, a \
                     Cloudflare e o próprio srv-local.",
                )
                .font(theme::sans(14.5))
                .color(INK_DIM),
            )
            .wrap(),
        );
        ui.add_space(6.0);

        // Pasta de instâncias.
        section(ui, "PASTA DE INSTÂNCIAS");
        let (root, root_error) = {
            let s = self.shell.backend.state();
            (s.root.clone(), s.root_error.clone())
        };
        if let Some(err) = &root_error {
            ui.label(
                RichText::new(format!("erro · {err}"))
                    .font(theme::sans(13.5))
                    .color(DANGER),
            );
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.root_input)
                    .font(theme::mono(12.5))
                    .hint_text(r"C:\Users\…\srv-local")
                    .desired_width(430.0),
            );
            if flat_button(ui, "GRAVAR", Tone::Primary).clicked()
                && !self.root_input.trim().is_empty()
            {
                self.submit(Job::SetRoot(self.root_input.trim().into()));
            }
            ui.add_enabled_ui(root.is_some(), |ui| {
                if flat_button(ui, "ABRIR PASTA", Tone::Secondary).clicked()
                    && let Some(root) = &root
                {
                    let _ = open::that_detached(root);
                }
            });
        });
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Aponta o app para outra pasta; para copiar as instâncias, use \
                     `srvctl root migrate <destino>`.",
                )
                .font(theme::sans(12.5))
                .color(INK_DIM),
            )
            .wrap(),
        );

        // Cloudflare.
        section(ui, "CLOUDFLARE");
        self.cloudflare_section(ui);

        // O próprio srv-local.
        section(ui, "SRV-LOCAL");
        let autostart = super::autostart_on();
        ui.horizontal(|ui| {
            led_dot(ui, if autostart { OK } else { INK_DIM }, false, 0.0);
            ui.label(
                RichText::new("Subir com o Windows")
                    .font(theme::strong(14.0))
                    .color(INK),
            );
            ui.label(
                RichText::new("— só na bandeja, no login")
                    .font(theme::sans(13.0))
                    .color(INK_DIM),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if autostart { "DESLIGAR" } else { "LIGAR" };
                if flat_button(ui, label, Tone::Secondary)
                    .on_hover_text(
                        r"grava HKCU\Software\Microsoft\Windows\CurrentVersion\Run\srv-local",
                    )
                    .clicked()
                {
                    self.shell.toggle_autostart();
                    ui.ctx().request_repaint();
                }
            });
        });
        ui.add_space(12.0);

        let available = self
            .shell
            .backend
            .state()
            .app_update
            .available()
            .map(str::to_owned);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Versão e atualização")
                    .font(theme::strong(14.0))
                    .color(INK),
            );
            ui.label(
                RichText::new(format!("v{}", srv_local::VERSION))
                    .font(theme::mono(12.0))
                    .color(INK_DIM),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(version) = &available {
                    if flat_button(ui, &format!("▲ ATUALIZAR PARA {version}"), Tone::Primary)
                        .clicked()
                    {
                        self.submit(Job::InstallAppUpdate);
                    }
                } else if flat_button(ui, "PROCURAR ATUALIZAÇÃO", Tone::Secondary).clicked() {
                    self.submit(Job::CheckAppUpdate);
                }
            });
        });
        ui.add(
            egui::Label::new(
                RichText::new(
                    "O app procura versão nova um minuto depois de abrir e a cada 6 horas. \
                     Atualizar não para os containers.",
                )
                .font(theme::sans(12.5))
                .color(INK_DIM),
            )
            .wrap(),
        );
        ui.add_space(12.0);

        let config_path = srv_local::config::Config::path()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("config.toml")
                    .font(theme::strong(14.0))
                    .color(INK),
            );
            ui.label(
                RichText::new(&config_path)
                    .font(theme::mono(12.0))
                    .color(INK_DIM),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if flat_button(ui, "ABRIR", Tone::Secondary).clicked()
                    && let Ok(path) = srv_local::config::Config::path()
                {
                    let _ = open::that_detached(path);
                }
            });
        });
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Guarda a pasta de instâncias, o domínio e os domínios antigos ainda por \
                     limpar; editar à mão vale ao reabrir o app.",
                )
                .font(theme::sans(12.5))
                .color(INK_DIM),
            )
            .wrap(),
        );
    }

    /// A parte da Cloudflare dentro de Configurações: token, zonas e domínio.
    fn cloudflare_section(&mut self, ui: &mut Ui) {
        let connected = self.shell.backend.state().cloudflare;
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Com um API token, o srv-local cria o túnel, as rotas e o DNS de cada \
                     instância sozinho e passa o token do túnel ao cloudflared. Nada de \
                     painel nem de .env.",
                )
                .font(theme::sans(13.5))
                .color(INK_DIM),
            )
            .wrap(),
        );
        ui.add_space(8.0);
        if connected {
            ui.horizontal(|ui| {
                led_dot(ui, OK, false, 0.0);
                ui.label(
                    RichText::new("TOKEN GUARDADO NO GERENCIADOR DE CREDENCIAIS")
                        .font(theme::strong(12.5))
                        .color(OK),
                );
            });
            ui.add_space(12.0);
            self.zone_picker(ui);
            ui.add_space(16.0);
            let has_domain = self.shell.backend.state().domain.is_some();
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(has_domain, |ui| {
                    if flat_button(ui, "SINCRONIZAR AGORA", Tone::Primary).clicked() {
                        self.submit(Job::Sync);
                    }
                });
                if flat_button(ui, "RELER ZONAS", Tone::Secondary).clicked() {
                    self.submit(Job::LoadZones);
                }
                if flat_button(ui, "DESCONECTAR", Tone::Danger).clicked() {
                    self.zones_requested = false;
                    self.submit(Job::CloudflareLogout);
                }
            });
            return;
        }
        self.zones_requested = false;
        if let Some(err) = self.shell.backend.state().zones_error.clone() {
            alarm(ui, "A CONEXÃO FALHOU", &err);
            ui.add_space(16.0);
        }
        caption(ui, "1 · CRIE UM API TOKEN COM");
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(PANEL)
            .stroke(Stroke::new(1.0, LINE))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                for line in [
                    "Conta  →  Cloudflare Tunnel         →  Editar",
                    "Conta  →  Access: Apps and Policies →  Editar   (só com [route.access])",
                    "Zona   →  DNS                       →  Editar",
                    "Zona   →  Zona                      →  Ler",
                ] {
                    ui.label(RichText::new(line).font(theme::mono(12.0)).color(INK));
                }
            });
        ui.add_space(6.0);
        if flat_button(ui, "↗ ABRIR API TOKENS NA CLOUDFLARE", Tone::Secondary).clicked() {
            let _ = open::that_detached("https://dash.cloudflare.com/profile/api-tokens");
        }
        ui.add_space(10.0);
        caption(ui, "2 · COLE O TOKEN");
        ui.add_space(4.0);
        // O campo mascara o token; o contador mostra que algo foi colado.
        let len = self.cf_token.trim().chars().count();
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.cf_token)
                    .password(!self.cf_show)
                    .font(theme::mono(13.0))
                    .hint_text("clique e cole com Ctrl+V")
                    .desired_width(340.0),
            );
            let toggle = if self.cf_show { "ESCONDER" } else { "MOSTRAR" };
            if flat_button(ui, toggle, Tone::Secondary).clicked() {
                self.cf_show = !self.cf_show;
            }
            ui.add_enabled_ui(len > 0, |ui| {
                if flat_button(ui, "CONECTAR", Tone::Primary).clicked() {
                    let token = std::mem::take(&mut self.cf_token);
                    self.cf_show = false;
                    self.submit(Job::CloudflareLogin(Secret(token.trim().to_owned())));
                }
            });
        });
        ui.add_space(4.0);
        let (text, color) = match len {
            0 => ("vazio".to_owned(), INK_DIM),
            n => (format!("{n} caracteres colados"), ACCENT),
        };
        ui.label(RichText::new(text).font(theme::mono(11.5)).color(color));
    }

    /// As zonas do token, uma por linha; clicar escolhe o domínio.
    fn zone_picker(&mut self, ui: &mut Ui) {
        let (zones, error, domain, busy) = {
            let s = self.shell.backend.state();
            (
                s.zones.clone(),
                s.zones_error.clone(),
                s.domain.clone(),
                s.busy.is_some(),
            )
        };
        let time = ui.input(|i| i.time);
        let count = zones
            .as_ref()
            .map_or(String::new(), |z| format!(" · {:02}", z.len()));
        caption(ui, &format!("DOMÍNIO · ZONAS QUE O TOKEN ENXERGA{count}"));
        ui.add_space(6.0);

        let Some(zones) = zones else {
            // No snapshot nada de API: só pinta o que foi fingido.
            if !self.zones_requested && self.snapshot.is_none() {
                self.zones_requested = true;
                self.submit(Job::LoadZones);
            }
            ui.horizontal(|ui| {
                led_dot(ui, WARN, true, time);
                ui.label(
                    RichText::new("lendo zonas…")
                        .font(theme::sans(14.0))
                        .color(INK_DIM),
                );
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
            return;
        };

        if zones.is_empty() {
            alarm(
                ui,
                "NENHUMA ZONA",
                error
                    .as_deref()
                    .unwrap_or(srv_local::cloudflare::NO_ZONES_HELP),
            );
            return;
        }

        let chosen = domain
            .as_deref()
            .and_then(|d| srv_local::cloudflare::zone_for(d, &zones))
            .map(|z| z.id.clone());
        let mut pick = None;
        for zone in &zones {
            let is_chosen = chosen.as_deref() == Some(zone.id.as_str());
            let response = zone_row(ui, zone, is_chosen, domain.as_deref(), time);
            if response.clicked() && !is_chosen && !busy {
                pick = Some(zone.name.clone());
            }
        }
        if let Some(name) = pick {
            self.submit(Job::SetDomain(name));
        }

        ui.add_space(10.0);
        match (&domain, &chosen) {
            (None, _) => {
                ui.horizontal_wrapped(|ui| {
                    led_dot(ui, DANGER, true, time);
                    ui.label(
                        RichText::new("SEM DOMÍNIO")
                            .font(theme::strong(12.5))
                            .color(DANGER),
                    );
                    ui.label(
                        RichText::new(
                            "o túnel não sobe e nada é publicado. Clique numa zona para usar.",
                        )
                        .font(theme::sans(13.5))
                        .color(INK_DIM),
                    );
                });
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(120));
            }
            (Some(d), None) => {
                ui.label(
                    RichText::new(format!(
                        "{d} não está em nenhuma zona deste token: a sincronização vai falhar. \
                         Escolha uma zona acima."
                    ))
                    .font(theme::sans(13.5))
                    .color(DANGER),
                );
            }
            (Some(_), Some(_)) => {
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Trocar de zona recria rotas e DNS no domínio novo e apaga os \
                             registros antigos que o srv-local criou.",
                        )
                        .font(theme::sans(13.5))
                        .color(INK_DIM),
                    )
                    .wrap(),
                );
            }
        }
        if let Some(err) = error {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("erro · {err}"))
                    .font(theme::sans(13.5))
                    .color(DANGER),
            );
        }
    }

    fn form_spec(&self) -> Result<NewInstance, String> {
        let f = &self.form;
        let port = match f.port.trim() {
            "" => None,
            p => Some(
                p.parse::<u16>()
                    .map_err(|_| format!("porta inválida: {p}"))?,
            ),
        };
        let subdomain = Some(f.subdomain.trim().to_owned()).filter(|s| !s.is_empty());
        let spec = NewInstance {
            name: f.name.trim().to_owned(),
            description: f.description.trim().to_owned(),
            image: f.image.trim().to_owned(),
            port,
            subdomain,
            enabled: f.enabled,
        };
        spec.validate().map_err(|e| format!("{e:#}"))?;
        Ok(spec)
    }
}

// ---------------------------------------------------------------- peças

#[derive(Clone, Copy)]
enum Tone {
    Primary,
    Secondary,
    Danger,
}

/// Botão de bancada: preenchimento chapado, canto de 2 px e estados claros.
/// O primário é o único cheio de acento; o perigo só ganha cor cheia no hover.
fn flat_button(ui: &mut Ui, label: &str, tone: Tone) -> egui::Response {
    let enabled = ui.is_enabled();
    let font = theme::strong(13.0);
    let probe = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), INK);
    let size = egui::vec2((probe.size().x + 26.0).max(48.0).ceil(), 31.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let (fill, border, text) = match (tone, enabled, hovered, pressed) {
        (_, false, _, _) => (BG, LINE, INK_DIM),
        (Tone::Primary, true, false, false) => (ACCENT, ACCENT, PAPER),
        (Tone::Primary, true, _, _) if pressed => (INK, INK, PAPER),
        (Tone::Primary, true, _, _) => (ACCENT_DARK, ACCENT_DARK, PAPER),
        (Tone::Secondary, true, false, false) => (PANEL, LINE_DARK, INK),
        (Tone::Secondary, true, _, _) if pressed => (INK, INK, PAPER),
        (Tone::Secondary, true, _, _) => (RAISED, INK, INK),
        (Tone::Danger, true, false, false) => (BG, DANGER, DANGER),
        (Tone::Danger, true, _, _) if pressed => (INK, INK, PAPER),
        (Tone::Danger, true, _, _) => (DANGER, DANGER, PAPER),
    };
    let p = ui.painter();
    p.rect_filled(rect, 2.0, fill);
    p.rect_stroke(
        rect.shrink(0.5),
        2.0,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, text);
    let pos = rect.center() - galley.size() / 2.0;
    ui.painter().galley(pos, galley, text);
    if hovered {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

fn line_color(kind: LineKind) -> Color32 {
    match kind {
        LineKind::Step => INK,
        LineKind::Ok => OK,
        LineKind::Error => DANGER,
        LineKind::Info => INK_DIM,
    }
}

/// Bloco de alarme: ponto vermelho, título e a explicação.
fn alarm(ui: &mut Ui, title: &str, text: &str) {
    // A moldura ocupa a largura do conteúdo: limita antes de abrir.
    let width = (ui.available_width() - 26.0).min(560.0);
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, DANGER))
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                led_dot(ui, DANGER, false, 0.0);
                ui.label(RichText::new(title).font(theme::strong(13.0)).color(DANGER));
            });
            ui.add(egui::Label::new(RichText::new(text).font(theme::sans(13.5)).color(INK)).wrap());
        });
}

/// Nome da situação da zona no painel; `active` não aparece.
fn zone_status(status: &str) -> Option<String> {
    match status {
        "active" => None,
        "pending" => Some("PENDENTE".into()),
        "initializing" => Some("INICIANDO".into()),
        "moved" => Some("MOVIDA".into()),
        "deleted" => Some("APAGADA".into()),
        "read only" => Some("SÓ LEITURA".into()),
        other => Some(other.to_uppercase()),
    }
}

/// Uma zona: `● exemplo.com ……… EM USO`. O acento marca a escolhida.
fn zone_row(
    ui: &mut Ui,
    zone: &srv_local::cloudflare::Zone,
    chosen: bool,
    domain: Option<&str>,
    time: f64,
) -> egui::Response {
    let width = ui.available_width().min(620.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 38.0), Sense::click());
    let hovered = response.hovered() && !chosen;
    let p = ui.painter();
    if chosen || hovered {
        p.rect_filled(rect, 0.0, RAISED);
    }
    if chosen {
        p.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(4.0, rect.height())),
            0.0,
            ACCENT,
        );
    }
    p.hline(
        rect.left()..=rect.right(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, LINE),
    );
    let left = rect.left() + 18.0;
    let mid = rect.center().y;
    paint_led(
        ui,
        egui::pos2(left, mid),
        if chosen { ACCENT } else { INK_DIM },
        false,
        time,
    );
    let p = ui.painter();
    let name = p.text(
        egui::pos2(left + 18.0, mid),
        egui::Align2::LEFT_CENTER,
        &zone.name,
        theme::strong(15.0),
        INK,
    );
    // Subdomínio da zona em uso: mostra o domínio inteiro ao lado.
    if chosen && let Some(d) = domain.filter(|d| !d.eq_ignore_ascii_case(&zone.name)) {
        p.text(
            egui::pos2(name.right() + 10.0, mid),
            egui::Align2::LEFT_CENTER,
            format!("→ {d}"),
            theme::mono(11.5),
            INK_DIM,
        );
    }
    let right = rect.right() - 14.0;
    let status = zone_status(&zone.status);
    let mut x = right;
    if let Some(status) = &status {
        let r = p.text(
            egui::pos2(x, mid),
            egui::Align2::RIGHT_CENTER,
            status,
            theme::strong(11.5),
            DANGER,
        );
        x = r.left() - 14.0;
    }
    let tag = if chosen {
        Some(("EM USO", ACCENT))
    } else if hovered {
        Some(("USAR", ACCENT))
    } else {
        None
    };
    if let Some((tag, color)) = tag {
        p.text(
            egui::pos2(x, mid),
            egui::Align2::RIGHT_CENTER,
            tag,
            theme::strong(11.5),
            color,
        );
    }
    if hovered {
        p.rect_stroke(
            rect.shrink(0.5),
            0.0,
            Stroke::new(1.0, ACCENT),
            StrokeKind::Inside,
        );
    }
    let response = if status.is_some() {
        response.on_hover_text("Zona ainda não ativa: o DNS só responde quando ela ativar.")
    } else {
        response
    };
    if chosen {
        response
    } else {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

fn access_summary(access: &RouteAccess) -> String {
    let mut who: Vec<String> = access.emails.clone();
    who.extend(access.domains.iter().map(|d| format!("@{d}")));
    who.extend(access.groups.iter().map(|g| format!("grupo {g}")));
    format!(
        "Cloudflare Access · {} · sessão {}",
        who.join(", "),
        access.session_duration()
    )
}

fn hook_text(hook: &Hook) -> String {
    match hook {
        Hook::Command(cmd) => cmd.clone(),
        Hook::Detailed(detail) => detail.run.clone(),
    }
}

/// Corta um texto com `…` para caber em `max_width` na fonte dada.
fn elide(ui: &Ui, text: &str, font: eframe::egui::FontId, max_width: f32) -> String {
    let width = |s: &str| {
        ui.painter()
            .layout_no_wrap(s.to_owned(), font.clone(), INK_DIM)
            .size()
            .x
    };
    if width(text) <= max_width {
        return text.to_owned();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>() + "…";
        let candidate = if chars.last() == Some(&' ') {
            candidate.trim_end().to_owned()
        } else {
            candidate
        };
        if width(&candidate) <= max_width {
            return candidate;
        }
    }
    "…".into()
}

/// Título de uma seção de Configurações, com a linha firme embaixo.
fn section(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(title).font(theme::strong(13.0)).color(INK));
    ui.add_space(3.0);
    rule_dark(ui);
    ui.add_space(8.0);
}

fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::strong(11.0)).color(INK_DIM));
}

fn field(ui: &mut Ui, value: &mut String, hint: &str) {
    ui.add(
        egui::TextEdit::singleline(value)
            .font(theme::sans(14.5))
            .hint_text(hint)
            .desired_width(340.0),
    );
}

fn rule(ui: &mut Ui) {
    let rect = ui.available_rect_before_wrap();
    let y = rect.top();
    ui.painter()
        .hline(rect.left()..=rect.right(), y, Stroke::new(1.0, LINE));
    ui.add_space(1.0);
}

fn rule_dark(ui: &mut Ui) {
    let rect = ui.available_rect_before_wrap();
    let y = rect.top();
    ui.painter()
        .hline(rect.left()..=rect.right(), y, Stroke::new(1.0, LINE_DARK));
    ui.add_space(1.0);
}

fn divider(ui: &mut Ui) {
    ui.add_space(8.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 20.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, LINE);
    ui.add_space(8.0);
}

/// LED de estado; piscando, alterna entre aceso e apagado.
fn led_dot(ui: &mut Ui, color: Color32, blink: bool, time: f64) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
    paint_led(ui, rect.center(), color, blink, time);
}

fn paint_led(ui: &Ui, center: egui::Pos2, color: Color32, blink: bool, time: f64) {
    let lit = !blink || (time * 2.5).sin() > -0.2;
    let p = ui.painter();
    let dim = color == INK_DIM || color == LINE_DARK;
    if dim || !lit {
        p.circle_filled(center, 4.3, BG);
        p.circle_stroke(center, 4.0, Stroke::new(1.3, LINE_DARK));
    } else {
        p.circle_filled(
            center,
            6.2,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 44),
        );
        p.circle_filled(center, 3.8, color);
    }
}

fn health_style(h: Health) -> (Color32, &'static str) {
    match h {
        Health::Up => (OK, "NO AR"),
        Health::Starting => (WARN, "SUBINDO"),
        Health::Degraded => (DANGER, "PROBLEMA"),
        Health::Down => (INK_DIM, "PARADA"),
        Health::Unknown => (INK_DIM, "SEM DOCKER"),
    }
}

fn status_badge(ui: &mut Ui, health: Health) {
    let (color, label) = health_style(health);
    egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(
            color.r(),
            color.g(),
            color.b(),
            28,
        ))
        .stroke(Stroke::new(1.0, color))
        .corner_radius(3.0)
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.label(RichText::new(label).font(theme::strong(11.5)).color(color));
        });
}

/// Uma linha da lista: `● nome / rota ………… ESTADO 2/2 BOOT`.
fn rack_row(
    ui: &mut Ui,
    st: &Status,
    selected: bool,
    domain: Option<&str>,
    time: f64,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 64.0), Sense::click());
    let hovered = response.hovered();
    let p = ui.painter();
    if selected || hovered {
        p.rect_filled(rect, 0.0, RAISED);
    }
    if selected {
        p.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(4.0, rect.height())),
            0.0,
            ACCENT,
        );
    }
    p.hline(
        rect.left()..=rect.right(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, LINE),
    );

    let mf = &st.instance.manifest;
    let left = rect.left() + 20.0;
    let mid = rect.center().y;
    let (color, label) = health_style(st.health);
    let led_color = if st.health == Health::Down && !mf.enabled {
        LINE_DARK
    } else {
        color
    };
    paint_led(
        ui,
        egui::pos2(left, mid),
        led_color,
        st.health == Health::Starting,
        time,
    );
    let p = ui.painter();
    let name_color = if mf.enabled { INK } else { INK_DIM };
    let right = rect.right() - 16.0;
    p.text(
        egui::pos2(left + 22.0, mid - 10.0),
        egui::Align2::LEFT_CENTER,
        &st.instance.name,
        theme::title(20.0),
        name_color,
    );
    let sub = match (&mf.route, st.instance.is_gateway(), domain) {
        (Some(r), _, _) => format!("{} → {}", r.subdomain, r.upstream),
        (None, true, Some(d)) => format!("*.{d}"),
        (None, true, None) => "sem domínio · túnel parado".into(),
        _ => "interna".into(),
    };
    let sub_room = (right - (left + 22.0) - 88.0).max(40.0);
    let sub = elide(ui, &sub, theme::mono(11.0), sub_room);
    p.text(
        egui::pos2(left + 22.0, mid + 11.0),
        egui::Align2::LEFT_CENTER,
        sub,
        theme::mono(11.0),
        INK_DIM,
    );
    p.text(
        egui::pos2(right, mid - 10.0),
        egui::Align2::RIGHT_CENTER,
        label,
        theme::strong(11.5),
        color,
    );
    let running = st.containers.iter().filter(|c| c.is_running()).count();
    let boot = if mf.enabled { "BOOT" } else { "MANUAL" };
    p.text(
        egui::pos2(right, mid + 11.0),
        egui::Align2::RIGHT_CENTER,
        format!("{running}/{} · {boot}", st.containers.len()),
        theme::mono(11.0),
        INK_DIM,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
