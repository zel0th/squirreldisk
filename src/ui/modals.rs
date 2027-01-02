//! Custom modal dialogs.

use super::app::{App, Modal, Target};
use super::theme::{lerp_color, with_alpha, Theme};
use super::widgets::{self, bold, cr, display, font, BtnStyle, Icon};
use crate::delete::Mode;
use crate::i18n::{tr, tr_phase, tr_reason, trf};
use crate::safety::Verdict;
use crate::sound::Sfx;
use crate::tree::fmt_size;
use eframe::egui::{self, Align2, Color32, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use std::f32::consts::TAU;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

thread_local! {
    /// Rects registered inside modal closures (which can't borrow `App`).
    static MARKS: std::cell::RefCell<Vec<(String, Rect)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(super) fn mark(name: impl Into<String>, rect: Rect) {
    MARKS.with(|m| m.borrow_mut().push((name.into(), rect)));
}

pub(super) fn form_qa_enabled() -> bool {
    crate::scan::demo::enabled() && std::env::var_os("SQD_NATIVE_FORM_REPORT").is_some()
}

fn dialog_qa_enabled() -> bool {
    crate::scan::demo::enabled() && (std::env::var_os("SQD_NATIVE_DIALOG_REPORT").is_some() || form_qa_enabled())
}

pub(super) fn clear_form_marks() { MARKS.with(|m| m.borrow_mut().clear()); }
pub(super) fn take_form_marks() -> Vec<(String, Rect)> { MARKS.with(|m| std::mem::take(&mut *m.borrow_mut())) }

/// A finished worker is not necessarily a successful removal. In particular
/// done counts attempts, and cancellation can leave some items untouched.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RemovalOutcome { Running, Success, Stopped, Problems }
impl RemovalOutcome {
    pub(super) fn from(finished: bool, cancelled: bool, done: u64, total: u64, errors: usize) -> Self {
        if !finished { Self::Running }
        else if cancelled && done < total { Self::Stopped }
        else if errors > 0 || done < total { Self::Problems }
        else { Self::Success }
    }
    pub(super) fn label(self) -> &'static str {
        match self { Self::Running => tr("Removing copies…"), Self::Success => tr("Done"),
            Self::Stopped => tr("Stopped"), Self::Problems => tr("Completed with problems") }
    }
    pub(super) fn color(self, theme: &Theme) -> Color32 {
        match self { Self::Success => theme.ok, Self::Stopped | Self::Problems => theme.warn,
            Self::Running => theme.danger }
    }
    fn key(self) -> &'static str {
        match self { Self::Running=>"running", Self::Success=>"success", Self::Stopped=>"stopped", Self::Problems=>"problems" }
    }
}

/// Show every error in bounded pages, with wrapped full text and a scrollable
/// body. Do not silently drop all but the first three paths.
pub(super) fn removal_error_details(ui: &mut Ui, region: Rect, errors: &[String], theme: &Theme, id: Id) {
    if errors.is_empty() || region.height() < 45.0 { return; }
    const PAGE: usize=10;
    let pages=errors.len().div_ceil(PAGE);
    let mut page=ui.ctx().data_mut(|d|d.get_temp::<usize>(id).unwrap_or(0)).min(pages-1);
    let p=ui.painter();
    p.rect_filled(region, cr(10.0), with_alpha(theme.warn,0.12));
    let caption=if errors.len()==1{tr("1 problem").to_string()}else{trf("{count} problems", &[("count",&errors.len())])};
    p.text(region.left_top()+Vec2::new(12.0,12.0),Align2::LEFT_CENTER,caption,bold(12.0),theme.warn);
    let body_top=if pages>1{
        let y=region.top()+24.0;
        let prev=Rect::from_min_size(Pos2::new(region.left()+8.0,y),Vec2::new(98.0,26.0));
        let next=Rect::from_min_size(Pos2::new(region.right()-106.0,y),Vec2::new(98.0,26.0));
        let before=page;
        if widgets::button_ex(ui,prev,id.with("prev"),tr("Previous"),None,BtnStyle::Subtle,theme,page>0).clicked(){page-=1;}
        if widgets::button_ex(ui,next,id.with("next"),tr("Next"),None,BtnStyle::Subtle,theme,page+1<pages).clicked(){page+=1;}
        if before!=page {ui.ctx().data_mut(|d|d.insert_temp(id,page));}
        ui.painter().text(Pos2::new(region.center().x,y+13.0),Align2::CENTER_CENTER,format!("{} / {}",page+1,pages),font(11.5),theme.text_dim);
        if dialog_qa_enabled(){mark("removal-error-next",next);mark(format!("removal-error-page-{page}"),region);}
        y+30.0
    }else{region.top()+26.0};
    let body=Rect::from_min_max(Pos2::new(region.left()+10.0,body_top),region.right_bottom()-Vec2::new(10.0,8.0));
    if body.height()<=0.0{return;}
    if dialog_qa_enabled(){mark("removal-errors",region);mark("removal-error-body",body);}
    ui.scope_builder(egui::UiBuilder::new().max_rect(body),|ui|{
        ui.set_clip_rect(body.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt(id.with(page)).max_height(body.height()).auto_shrink([false,false]).show(ui,|ui|{
            for e in errors.iter().skip(page*PAGE).take(PAGE){
                ui.add(egui::Label::new(egui::RichText::new(e).font(font(11.5)).color(theme.text_dim)).wrap());
            }
        });
    });
}

/// Draws backdrop + card; returns whether the backdrop was clicked.
pub(super) fn modal_frame(ctx: &egui::Context, opened: Instant, size: Vec2, theme: &Theme, add: impl FnOnce(&mut Ui, Rect)) -> bool {
    let screen = ctx.content_rect();
    let t = (opened.elapsed().as_secs_f32() / 0.18).min(1.0);
    let e = 1.0 - (1.0 - t).powi(3);
    let mut backdrop_clicked = false;
    egui::Area::new(Id::new("modal")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        let resp = ui.allocate_rect(screen, Sense::click());
        ui.painter().rect_filled(screen, cr(0.0), with_alpha(Color32::from_rgb(8, 5, 14), 0.55 * e));
        let size = Vec2::new(size.x.min(screen.width() - 32.0), size.y.min(screen.height() - 32.0));
        let card = Rect::from_center_size(screen.center() + Vec2::new(0.0, (1.0 - e) * 8.0), size);
        let p = ui.painter();
        widgets::shadow(p, card, 14.0, 1.3 * e, theme);
        p.rect_filled(card, cr(14.0), with_alpha(lerp_color(theme.surface, theme.bg_top, 0.3), e));
        p.rect_stroke(card, cr(14.0), Stroke::new(1.0, with_alpha(theme.stroke, e)), egui::StrokeKind::Inside);
        if form_qa_enabled() { mark("form-card", card); }
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                backdrop_clicked = !card.contains(pos);
            }
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
            ui.set_clip_rect(card.intersect(ui.clip_rect()));
            add(ui, card);
        });
    });
    backdrop_clicked
}

pub(super) fn title(ui: &Ui, card: Rect, text: &str, sub: Option<&str>, theme: &Theme) {
    let p = ui.painter();
    let width = (card.width() - 92.0).max(0.0);
    let f = display(19.0);
    let label = widgets::truncate(p, text, &f, width);
    let r = Rect::from_min_size(card.left_top() + Vec2::new(28.0, 26.0), Vec2::new(width, 26.0));
    p.with_clip_rect(r.intersect(p.clip_rect())).text(r.left_top(), Align2::LEFT_TOP, &label, f, theme.text);
    if label != text { ui.interact(r, Id::new("modal-title-tip"), Sense::hover()).on_hover_text(text); }
    if let Some(s) = sub {
        let f = font(12.5);
        let r = Rect::from_min_size(card.left_top() + Vec2::new(28.0, 58.0), Vec2::new((card.width()-56.0).max(0.0), 24.0));
        let label = widgets::truncate(p, s, &f, r.width());
        p.with_clip_rect(r.intersect(p.clip_rect())).text(r.left_top(), Align2::LEFT_TOP, &label, f, theme.text_dim);
        if label != s { ui.interact(r, Id::new("modal-subtitle-tip"), Sense::hover()).on_hover_text(s); }
    }
}

/// A settings row measures both wrapped labels before positioning the control.
/// A very narrow row stacks the control below the text instead of covering it.
fn setting_row(ui: &Ui, key: &str, x: f32, y: f32, w: f32, control_w: f32, control_h: f32, label: &str, sub: &str, theme: &Theme) -> (Rect, f32) {
    let cw = control_w.min(w);
    let stacked = cw > 0.0 && w - cw - 14.0 < 165.0;
    let room = if stacked || cw <= 0.0 { w } else { w - cw - 14.0 };
    let p = ui.painter();
    let title = p.layout(label.to_string(), bold(13.5), theme.text, room.max(1.0));
    let desc = p.layout(sub.to_string(), font(11.5), theme.text_dim, room.max(1.0));
    let th = title.size().y + desc.size().y + 4.0;
    let h = if stacked { th + 6.0 + control_h } else { th.max(control_h) };
    let top = y + if stacked { 0.0 } else { (h - th) / 2.0 };
    let ty = top + title.size().y + 4.0;
    let text_rect = Rect::from_min_size(Pos2::new(x, top), Vec2::new(room, th));
    let ctl = Rect::from_min_size(Pos2::new(x+w-cw, if stacked { y+th+6.0 } else { y+(h-control_h)/2.0 }), Vec2::new(cw,control_h));
    let ink=p.with_clip_rect(text_rect.intersect(p.clip_rect()));
    ink.galley(Pos2::new(x, top), title, theme.text);
    ink.galley(Pos2::new(x, ty), desc, theme.text_dim);
    if form_qa_enabled() {
        mark(format!("setting:{key}:text"), text_rect);
        if cw > 0.0 { mark(format!("setting:{key}:control"), ctl); }
    }
    (ctl, h + 12.0)
}

pub(super) fn close_button(ui: &mut Ui, card: Rect, theme: &Theme) -> bool {
    let r = Rect::from_center_size(Pos2::new(card.right() - 30.0, card.top() + 32.0), Vec2::splat(30.0));
    mark("modal-close", r);
    widgets::icon_button(ui, r, Id::new("modal-close"), Icon::Close, theme, true).clicked()
}

pub(super) fn wrapped(ui: &Ui, pos: Pos2, width: f32, text: &str, f: egui::FontId, color: Color32) -> f32 {
    let g = ui.painter().layout(text.to_string(), f, color, width);
    let h = g.size().y;
    ui.painter().galley(pos, g, color);
    h
}

/// Hosted-only resize diagnostic. Unlike the headless geometry helper, this
/// runs inside eframe's actual native-window UI callback and requests native
/// viewport sizes. No input events invoke scan, connection or deletion.
pub struct FormQa {
    report: std::fs::File,
    index: usize,
    phase: u8,
    frames: usize,
    started: Instant,
    ok: bool,
}
impl FormQa {
    pub fn from_env() -> Option<Self> {
        if !form_qa_enabled() {return None;}
        let path=std::env::var_os("SQD_NATIVE_FORM_REPORT")?;
        let report=std::fs::File::create(path).unwrap_or_else(|e|{
            eprintln!("native form QA cannot create its diagnostic report: {e}");
            std::process::exit(1);
        });
        Some(Self {report,index:0,phase:0,frames:0,started:Instant::now(),ok:true})
    }
    /// Persist every completed/failed case before proceeding so a timeout
    /// or later window failure cannot erase the preceding evidence.
    fn record(&mut self,line:&str) {
        use std::io::Write;
        if let Err(e)=writeln!(self.report,"{line}").and_then(|_|self.report.flush()).and_then(|_|self.report.sync_data()) {
            eprintln!("native form QA could not persist a case: {e}");
            std::process::exit(1);
        }
    }
}
impl App {
    pub fn form_qa_frame(&mut self, ui:&mut Ui) {
        use super::app::{Screen,Session,RcloneState};
        let mut q=self.form_qa.take().expect("QA state");
        let ctx=ui.ctx().clone();
        let modes=["settings","ssh","ssh-auth","cloud-list","cloud-provider","cloud-form","duplicates","duplicates-empty","dupes-confirm","cleanup"];
        // Descending dimensions keep the same live form and its edit state
        // across both resize operations, rather than recreating it.
        let sizes=[(1180.0,760.0),(980.0,620.0),(860.0,560.0)];
        let languages=["ru","en"];
        let combo=q.index/(sizes.len()*modes.len());
        if combo>=languages.len(){
            std::process::exit(if q.ok{0}else{1});
        }
        let lang=languages[combo];
        let size=sizes[q.index%sizes.len()];
        let mode=modes[(q.index/sizes.len())%modes.len()];
        let first_size=q.index%sizes.len()==0;
        let content=ctx.content_rect().size();
        let layout=ui.max_rect().size();
        let (inner,monitor,native_ppp)=ctx.input(|i|{
            let viewport=i.viewport();
            (viewport.inner_rect,viewport.monitor_size,viewport.native_pixels_per_point)
        });
        // The native size must be observed, never inferred from the layout.
        let actual=inner.map(|r|r.size());
        let reached=actual.is_some_and(|a|(a.x-size.0).abs()<=8.0&&(a.y-size.1).abs()<=8.0);
        let dims=|v:Option<Vec2>|v.map(|s|format!("{:.2}x{:.2}",s.x,s.y)).unwrap_or_else(||"missing".into());
        let native_inner=inner.map(|r|format!("{:.2},{:.2},{:.2},{:.2}",r.min.x,r.min.y,r.max.x,r.max.y)).unwrap_or_else(||"missing".into());
        let native_scale=native_ppp.map(|p|format!("{p:.3}")).unwrap_or_else(||"missing".into());
        let observed=format!("native_inner={native_inner} actual={} monitor={} content={:.2}x{:.2} layout={:.2}x{:.2} native_ppp={native_scale} pixels_per_point={:.3}",dims(actual),dims(monitor),content.x,content.y,layout.x,layout.y,ctx.pixels_per_point());
        if q.phase==0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(size.0,size.1)));
            q.started=Instant::now();q.phase=1;q.frames=0;
        } else if q.phase==1 && reached {
            if first_size {
            crate::i18n::set_language(lang);
            super::app::install_fonts(&ctx,lang,false);
            self.settings.language=lang.into();self.settings.sound=false;
            self.modal=None;self.screen=Screen::Home;
            for session in &self.sessions {session.progress.cancel.store(true,Ordering::Relaxed);}
            self.sessions.clear();self.cleanup=None;self.dupes=None;
            self.ssh_hosts=vec!["synthetic-remote-".repeat(9)];
            self.settings.ssh_history=vec!["fake-ssh-history-".repeat(4)];
            let long="synthetic-long-value-".repeat(14);
            *self.rclone.lock().unwrap()=RcloneState::Ready((0..8).map(|n|crate::rclone::Remote{name:format!("fake-{n}-{}",long),kind:"sftp".into(),params:vec![]}).collect());
            match mode {
                "settings"=>{self.settings_scroll=0.0;self.lang_picker=false;self.open_modal(Modal::Settings);}
                "ssh"=>self.open_modal(Modal::Ssh {host:long.clone(),path:format!("/{long}")}),
                "ssh-auth"=>self.open_modal(Modal::SshAuth {host:long.clone(),path:"/qa".into(),secret:long.clone(),retry:false}),
                "cloud-list"=>self.open_modal(Modal::Rclone {path:format!("fake:{long}"),confirm_remove:None}),
                "cloud-provider"=>self.open_modal(Modal::CloudAccount(Box::new(super::cloud::AccountForm::new(String::new())))),
                "cloud-form"=>self.open_modal(Modal::CloudAccount(Box::new(super::cloud::AccountForm::qa_long_form()))),
                "duplicates"=>{self.dupes=Some(super::dupes::DupesUi::qa_long_form());self.screen=Screen::Dupes;}
                "duplicates-empty"=>{self.dupes=Some(super::dupes::DupesUi::new());self.screen=Screen::Dupes;}
                "dupes-confirm"=>{self.dupes=Some(super::dupes::DupesUi::qa_long_form());self.open_modal(Modal::DupesConfirm{ack:false,permanent:true});}
                "cleanup"=>{
                    let target=Target::Folder("/SquirrelDisk-Form-QA".into());
                    let mut s=Session::new(target.clone());s.title=long.clone();
                    self.sessions.push(s);
                    self.open_cleanup();
                    if let Some(c)=&mut self.cleanup{c.target=Some(target);}
                }
                _=>unreachable!(),
            }
            self.modal_opened=Instant::now()-std::time::Duration::from_secs(1);
            }
            q.phase=2;q.frames=0;
        } else if q.phase==1 && q.started.elapsed()>std::time::Duration::from_secs(8) {
            q.ok=false;
            if first_size {
                // Without the initial 1180x760 window, this form was never
                // opened. Do not render the previous form at smaller sizes.
                q.record(&format!("{lang} {}x{} {mode} {observed} attempted=true initialized=false status=start_size_unreachable resize=false pass=false",size.0,size.1));
                for skipped in &sizes[1..] {
                    q.record(&format!("{lang} {}x{} {mode} attempted=false initialized=false status=not_initialized observed_at=failed_start {observed} resize=false pass=false",skipped.0,skipped.1));
                }
                q.index+=sizes.len();
            } else {
                q.record(&format!("{lang} {}x{} {mode} {observed} attempted=true initialized=true status=resize_timeout resize=false pass=false",size.0,size.1));
                q.index+=1;
            }
            q.phase=0;
        } else if q.phase==2 {
            self.marks.clear();clear_form_marks();
            let screen=ctx.content_rect();
            match mode {
                "duplicates"|"duplicates-empty"=>self.dupes_ui(ui,screen),
                "cleanup"=>self.cleanup_ui(ui,screen),
                _=>self.modal_ui(&ctx)
            }
            // Direct screen functions do not call modal_ui's mark flush.
            for(key,r) in take_form_marks(){self.marks.insert(key,r);}
            q.frames+=1;
            if q.frames>=4{
                let rect=|k:&str|self.marks.get(k).copied().unwrap_or(Rect::NOTHING);
                let inside=|o:Rect,i:Rect|i.is_positive()&&o.expand(1.0).contains(i.min)&&o.expand(1.0).contains(i.max);
                let horizontal=|o:Rect,i:Rect|i.is_positive()&&i.left()>=o.left()-1.0&&i.right()<=o.right()+1.0;
                let separated=|a:Rect,b:Rect|a.is_positive()&&b.is_positive()&&!a.shrink(0.5).intersects(b.shrink(0.5));
                let card=rect("form-card");
                let mut fields=0;
                let mut fields_ok=true;
                for(key,bounds)in &self.marks{
                    if let Some(prefix)=key.strip_suffix(":bounds").filter(|s|s.starts_with("field:")){
                        fields+=1;
                        fields_ok&=inside(*bounds,rect(&format!("{prefix}:actual")));
                    }
                }
                let detail=match mode{
                    "settings"=>{
                        let mut pairs=0;let mut ok=true;
                        for(key,text)in &self.marks {
                            if let Some(prefix)=key.strip_suffix(":text").filter(|k|k.starts_with("setting:")){
                                ok&=horizontal(card,*text);
                                if let Some(control)=self.marks.get(&format!("{prefix}:control")){
                                    pairs+=1;ok&=horizontal(card,*control)&&separated(*text,*control);
                                }
                            }
                        }
                        ok&&pairs>=8
                    }
                    "ssh"=>fields>=2&&inside(card,rect("ssh-footer"))&&self.marks.iter().filter(|(k,_)|k.starts_with("field:")&&k.ends_with(":bounds")).all(|(_,r)|inside(card,*r)&&r.bottom()<rect("ssh-footer").top()),
                    "ssh-auth"=>fields>=1&&inside(card,rect("auth-footer"))&&self.marks.iter().filter(|(k,_)|k.starts_with("field:")&&k.ends_with(":bounds")).all(|(_,r)|inside(card,*r)&&r.bottom()<rect("auth-footer").top()),
                    "cloud-list"=>fields>=1&&inside(card,rect("cloud-list"))&&inside(card,rect("cloud-location"))&&inside(card,rect("cloud-footer"))&&rect("cloud-list").bottom()<rect("cloud-location").top()&&rect("cloud-location").bottom()<rect("cloud-footer").top(),
                    "cloud-provider"=>inside(card,rect("account-body"))&&inside(card,rect("account-footer"))&&rect("account-body").bottom()<rect("account-footer").top(),
                    "cloud-form"=>{
                        let body=rect("account-body");
                        let mut pairs=0;let mut ok=inside(card,body)&&inside(card,rect("account-footer"))&&body.bottom()<rect("account-footer").top();
                        for(key,label)in &self.marks{
                            if let Some(k)=key.strip_prefix("account-label-"){pairs+=1;let f=rect(&format!("account-field-{k}"));ok&=horizontal(body,*label)&&horizontal(body,f)&&separated(*label,f);}
                        }
                        ok&&pairs>=2&&fields>=3
                    }
                    "duplicates"=>{
                        let left=rect("dupes-left");let search=rect("dupes-search");let filters=rect("dupes-filters");let sort=rect("dupes-sort");let pref=rect("dupes-rule-preference");
                        let mut ok=inside(screen,left)&&inside(left,search)&&inside(left,filters)&&inside(left,sort)&&separated(search,filters)&&separated(search,sort)&&separated(filters,sort)&&horizontal(left,pref)&&rect("dupes-list").height()>0.0&&rect("dupes-list").bottom()<rect("dupes-actions").top();
                        for (k,r) in &self.marks{if k.starts_with("dupes-rule-") && k!="dupes-rule-preference"&&k!="dupes-rules-area" {ok&=horizontal(left,*r)&&separated(pref,*r);}}
                        let places=rect("dupes-places-left");let add=rect("dupes-add-button");
                        ok&=inside(left,places)&&inside(places,add);
                        if self.marks.contains_key("dupes-add-ink"){ok&=inside(add,rect("dupes-add-ink"));}
                        let mut chips=0;
                        for(k,r) in &self.marks{
                            if let Some(prefix)=k.strip_suffix("-bounds").filter(|p|p.starts_with("dupes-place-")){
                                chips+=1;ok&=inside(places,*r)&&separated(*r,add)&&inside(*r,rect(&format!("{prefix}-ink")));
                            }
                        }
                        let preview=rect("dupes-preview-inner");
                        ok&=inside(screen,preview)&&inside(preview,rect("dupes-preview-heading-ink"))&&inside(preview,rect("dupes-preview-desc-ink"))&&separated(rect("dupes-preview-heading-ink"),rect("dupes-preview-desc-ink"));
                        ok&&fields>=1&&chips>=1
                    }
                    "duplicates-empty"=>{
                        let left=rect("dupes-left");let places=rect("dupes-places-left");let add=rect("dupes-add-button");let note=rect("dupes-add-note-ink");
                        let preview=rect("dupes-preview-inner");let heading=rect("dupes-preview-heading-ink");let desc=rect("dupes-preview-desc-ink");
                        inside(screen,left)&&inside(left,places)&&inside(places,add)&&inside(add,rect("dupes-add-ink"))&&inside(places,note)&&separated(add,note)&&
                        inside(screen,preview)&&inside(preview,heading)&&inside(preview,desc)&&separated(heading,desc)&&inside(rect("dupes-list"),rect("dupes-empty-list-ink"))
                    }
                    "dupes-confirm"=>inside(card,rect("dupes-confirm-body"))&&inside(card,rect("dupes-confirm-ack"))&&inside(card,rect("dupes-confirm-go"))&&rect("dupes-confirm-body").bottom()<=rect("dupes-confirm-ack").top()&&rect("dupes-confirm-ack").bottom()<=rect("dupes-confirm-go").top()&&!self.marks.contains_key("dupes-confirm-enabled"),
                    "cleanup"=>inside(screen,rect("cleanup-title"))&&inside(screen,rect("cleanup-again"))&&inside(screen,rect("cleanup-change"))&&separated(rect("cleanup-title"),rect("cleanup-again"))&&separated(rect("cleanup-title"),rect("cleanup-change")),
                    _=>false,
                };
                let long="synthetic-long-value-".repeat(14);
                let retained=match &self.modal{
                    Some(Modal::Ssh {host,path})=>host==&long&&path==&format!("/{long}"),
                    Some(Modal::SshAuth {secret,..})=>secret==&long,
                    Some(Modal::Rclone {path,..})=>path==&format!("fake:{long}"),
                    Some(Modal::CloudAccount(f)) if mode=="cloud-form"=>f.qa_values_retained(),
                    _ if mode=="duplicates"=>self.dupes.as_ref().is_some_and(|d|d.qa_values_retained()),
                    _=>true,
                };
                let pass=reached&&fields_ok&&detail&&retained;
                q.ok&=pass;
                q.record(&format!("{lang} {}x{} {mode} {observed} attempted=true initialized=true status=rendered resize={reached} fields={fields} field_bounds={fields_ok} separated={detail} retained={retained} input_events=none pass={pass}",size.0,size.1));
                q.index+=1;q.phase=0;
            }
        }
        self.form_qa=Some(q);
        ctx.request_repaint_after(std::time::Duration::from_millis(40));
    }
}

impl App {
    /// Hosted demo diagnostic renders the production confirmation entry point
    /// with synthetic nodes, without reading or deleting those paths.
    pub fn verify_delete_dialog_if_requested(&mut self) {
        if !crate::scan::demo::enabled() { return; }
        let Some(report) = std::env::var_os("SQD_NATIVE_DIALOG_REPORT") else { return };
        use super::app::Session;
        use crate::tree::{Kind, Source, Tree};
        let mut session = Session::new(Target::Folder("/Library/Caches/SquirrelDisk-fixture".into()));
        let mut tree = Tree::new("/Library/Caches/SquirrelDisk-fixture", "Fixture", Source::Local);
        let root = tree.root;
        let mut nodes = Vec::new();
        for n in 0..6 {
            nodes.push(tree.add_child_sized(root, &format!("Synthetic-long-name-{n}-{}", "abcdefgh".repeat(16)), Kind::File, 65536, 1));
        }
        session.tree = Arc::new(std::sync::RwLock::new(tree));
        self.sessions.push(session);
        let mut text = String::new();
        let mut success = true;
        for language in ["ru", "en"] {
            crate::i18n::set_language(language);
            for (width, height) in [(860.0, 560.0), (1180.0, 760.0)] {
                for selected in 0..4 {
                    self.open_delete_nodes(0, nodes.clone());
                    if let Some(Modal::ConfirmDelete { mode, .. }) = &mut self.modal { *mode = selected; }
                    let ctx = egui::Context::default();
                    super::app::install_fonts(&ctx, language, false);
                    self.modal_opened = Instant::now() - std::time::Duration::from_secs(1);
                    let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))), ..Default::default() };
                    for _ in 0..3 {
                        self.marks.clear();
                        let _ = ctx.run_ui(input(), |ui| self.modal_ui(ui.ctx()));
                    }
                    let rect = |key: &str| self.marks.get(key).copied().unwrap_or(Rect::NOTHING);
                    let card = rect("delete-card");
                    let body = rect("delete-body");
                    let ack = rect("ack");
                    let ack_text = rect("ack-text");
                    let go = rect("del-go");
                    let go_text = rect("del-go-text");
                    let cancel = rect("del-cancel");
                    let inside = |outer: Rect, inner: Rect| inner.is_positive() && outer.contains(inner.min) && outer.contains(inner.max);
                    let warning = rect("delete-warning");
                    let labels = inside(ack, ack_text) && inside(go, go_text);
                    let footer = inside(card, body) && inside(card, ack) && inside(card, go) && inside(card, cancel)
                        && body.bottom() <= ack.top() && ack.bottom() <= go.top() && cancel.right() < go.left();
                    let warning_fits = selected != 1 || (inside(card, warning) && body.bottom() <= warning.top() && warning.bottom() <= ack.top());
                    let modes_fit = (0..4).all(|k| self.marks.contains_key(&format!("mode-{k}-fits")));
                    let ack_required = !self.marks.contains_key("del-go-enabled");
                    let before = labels && footer && warning_fits && modes_fit && ack_required;
                    let review_next=rect("delete-review-next");
                    let first_page=self.marks.contains_key("delete-review-page-0") && inside(body,review_next);
                    for pressed in [true,false]{
                        let mut raw=input();let pos=review_next.center();
                        raw.events=vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}];
                        self.marks.clear();let _=ctx.run_ui(raw,|ui|self.modal_ui(ui.ctx()));
                    }
                    let review_ok=first_page && self.marks.contains_key("delete-review-page-1");
                    // Click inside the actual label, not the checkbox glyph.
                    let point = ack_text.center();
                    for pressed in [true, false] {
                        let mut raw = input();
                        raw.events = vec![egui::Event::PointerMoved(point), egui::Event::PointerButton { pos: point, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }];
                        self.marks.clear();
                        let _ = ctx.run_ui(raw, |ui| self.modal_ui(ui.ctx()));
                    }
                    let toggled = matches!(&self.modal, Some(Modal::ConfirmDelete { ack: true, .. }));
                    let enabled = self.marks.contains_key("del-go-enabled");
                    let expected_enabled = selected < 2; // backup destinations intentionally empty
                    let pass = before && review_ok && toggled && enabled == expected_enabled;
                    success &= pass;
                    text.push_str(&format!("{language} {width}x{height} mode={selected} in_bounds={before} labels={labels} footer={footer} warning={warning_fits} modes={modes_fit} review_all={review_ok} ack_required={ack_required} label_click={toggled} action_enabled={enabled} pass={pass}\n"));
                }
            }
        }
        #[cfg(target_os = "macos")]
        for language in ["ru", "en"] {
            crate::i18n::set_language(language);
            for (width, height) in [(860.0, 560.0), (1180.0, 760.0)] {
                self.open_modal(Modal::FullDiskAccess { target: Target::Folder("/SquirrelDisk-fda-fixture".into()), checked: None });
                self.modal_opened = Instant::now() - std::time::Duration::from_secs(1);
                let ctx = egui::Context::default();
                super::app::install_fonts(&ctx, language, false);
                let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))), ..Default::default() };
                for _ in 0..3 {
                    self.marks.clear();
                    let _ = ctx.run_ui(input(), |ui| self.modal_ui(ui.ctx()));
                }
                let rect = |k: &str| self.marks.get(k).copied().unwrap_or(Rect::NOTHING);
                let inside = |outer: Rect, inner: Rect| inner.is_positive() && outer.contains(inner.min) && outer.contains(inner.max);
                let card = rect("fda-card");
                let body = rect("fda-body");
                let open = rect("fda-open");
                let skip = rect("fda-skip");
                let title = rect("fda-title");
                let close = rect("modal-close");
                let header = inside(card, title) && title.right() < close.left();
                let buttons = inside(card, body) && inside(card, open) && inside(card, skip) && !open.intersects(skip)
                    && inside(open, rect("fda-open-text")) && inside(skip, rect("fda-skip-text"))
                    && body.bottom() <= open.top() && body.bottom() <= skip.top();
                let text_fits = ["fda-intro", "fda-step-0", "fda-step-1", "fda-step-2", "fda-note"].iter().all(|k| inside(body, rect(k)));
                let geometry = header && buttons && text_fits;
                // Do not click System Settings, probe protected directories,
                // or claim a real grant. The skip action starts only fake data.
                let point = skip.center();
                for pressed in [true, false] {
                    let mut raw = input();
                    raw.events = vec![egui::Event::PointerMoved(point), egui::Event::PointerButton { pos: point, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }];
                    self.marks.clear();
                    let _ = ctx.run_ui(raw, |ui| self.modal_ui(ui.ctx()));
                }
                let skipped = self.modal.is_none() && self.sessions.iter().any(|s| matches!(&s.target, Target::Folder(p) if p == std::path::Path::new("/SquirrelDisk-fda-fixture")));
                let pass = geometry && skipped;
                success &= pass;
                text.push_str(&format!("FDA {language} {width}x{height} in_bounds={geometry} header={header} buttons={buttons} text={text_fits} demo_skip={skipped} pass={pass}\n"));
            }
        }
        // A fake already-finished progress object drives the exact result
        // modal; it never creates a worker or performs any file operation.
        for language in ["ru","en"] {
            crate::i18n::set_language(language);
            for (width,height) in [(860.0,560.0),(1180.0,760.0)]{
                for (kind,cancelled,done,error_count) in [("success",false,12u64,0usize),("problems",false,12,12),("stopped",true,3,12)]{
                    let job=Arc::new(crate::delete::DeleteProgress::default());
                    job.total_items.store(12,Ordering::Relaxed);job.done_items.store(done,Ordering::Relaxed);
                    job.finished.store(true,Ordering::Relaxed);job.cancel.store(cancelled,Ordering::Relaxed);
                    *job.errors.lock().unwrap()=(0..error_count).map(|i|format!("Synthetic problem {i}: /fixture/{}", "Long-name-".repeat(12))).collect();
                    self.sessions[0].delete=Some(job.clone());
                    self.open_modal(Modal::Deleting{session:0,finished_at:Some(Instant::now())});
                    self.modal_opened=Instant::now()-std::time::Duration::from_secs(1);
                    let ctx=egui::Context::default();super::app::install_fonts(&ctx,language,false);
                    let input=||egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,Vec2::new(width,height))),..Default::default()};
                    for _ in 0..3{self.marks.clear();let _=ctx.run_ui(input(),|ui|self.modal_ui(ui.ctx()));}
                    let rect=|key:&str|self.marks.get(key).copied().unwrap_or(Rect::NOTHING);
                    let card=rect(&format!("delete-result-{kind}"));let label=rect("delete-result-label");let close=rect("delete-result-close");
                    let inside=|outer:Rect,inner:Rect|inner.is_positive()&&outer.contains(inner.min)&&outer.contains(inner.max);
                    let status=inside(card,label)&&inside(card,close)&&!label.intersects(close);
                    let mut details=error_count==0 && !self.marks.contains_key("removal-errors");
                    if error_count>0{
                        let region=rect("removal-errors");let body=rect("removal-error-body");let next=rect("removal-error-next");
                        details=inside(card,region)&&inside(region,body)&&inside(region,next)&&region.bottom()<close.top();
                        for pressed in [true,false]{
                            let pos=next.center();let mut raw=input();
                            raw.events=vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}];
                            self.marks.clear();let _=ctx.run_ui(raw,|ui|self.modal_ui(ui.ctx()));
                        }
                        details&=self.marks.contains_key("removal-error-page-1");
                    }
                    let pass=status&&details&&job.errors.lock().unwrap().len()==error_count;
                    success&=pass;text.push_str(&format!("OUTCOME {language} {width}x{height} {kind} status={status} error_review={details} pass={pass}\n"));
                    self.sessions[0].delete=None;self.modal=None;
                }
            }
        }
        success &= std::fs::write(report, text).is_ok();
        std::process::exit(if success { 0 } else { 1 });
    }

    pub fn modal_ui(&mut self, ctx: &egui::Context) {
        let Some(modal) = self.modal.take() else { return };
        MARKS.with(|m| m.borrow_mut().clear());
        let keep = match modal {
            Modal::Settings => self.settings_modal(ctx),
            Modal::Ssh { host, path } => self.ssh_modal(ctx, host, path),
            Modal::Rclone { path, confirm_remove } => self.cloud_modal(ctx, path, confirm_remove),
            Modal::CloudAccount(f) => self.account_modal(ctx, f),
            Modal::ConfirmDelete { session, items, mode, backup_folder, backup_remote, ack, secure } => {
                self.confirm_delete_modal(ctx, session, items, mode, backup_folder, backup_remote, ack, secure)
            }
            Modal::Deleting { session, finished_at } => self.deleting_modal(ctx, session, finished_at),
            Modal::Error { title: t, message } => self.error_modal(ctx, t, message),
            Modal::SshAuth { host, path, secret, retry } => self.ssh_auth_modal(ctx, host, path, secret, retry),
            Modal::DupesConfirm { ack, permanent } => self.dupes_confirm_modal(ctx, ack, permanent),
            Modal::DupesRemoving { finished_at } => self.dupes_removing_modal(ctx, finished_at),
            #[cfg(target_os = "macos")]
            Modal::FullDiskAccess { target, checked } => self.full_disk_access_modal(ctx, target, checked),
        };
        // a modal may have opened another one
        if self.modal.is_none() {
            self.modal = keep;
        }
        let qa = dialog_qa_enabled();
        for (name, rect) in MARKS.with(|m| std::mem::take(&mut *m.borrow_mut())) {
            if qa { self.marks.insert(name, rect); } else { self.mark(name, rect); }
        }
    }

    fn ssh_auth_modal(&mut self, ctx: &egui::Context, host: String, path: String, mut secret: String, retry: bool) -> Option<Modal> {
        let theme = self.theme.clone();
        let mut close = false;
        let mut go = false;
        let bd = modal_frame(ctx, self.modal_opened, Vec2::new(500.0, 290.0), &theme, |ui, card| {
            title(ui, card, tr("Authentication needed"), Some(&trf("{host} needs your SSH key passphrase or password.", &[("host", &host)])), &theme);
            close = close_button(ui, card, &theme);
            let x0 = card.left() + 28.0;
            let w = card.width() - 56.0;
            let mut y = card.top() + 96.0;
            ui.painter().text(Pos2::new(x0, y), Align2::LEFT_TOP, tr("PASSPHRASE OR PASSWORD"), bold(11.0), theme.text_faint);
            y += 18.0;
            let r = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, 38.0));
            let id = Id::new("ssh-secret");
            let resp = widgets::framed_text_input(ui, r, id, &mut secret, "", &theme, true);
            if !resp.has_focus() && secret.is_empty() { resp.request_focus(); }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                go = true;
            }
            y += 48.0;
            let note = if retry { tr("That didn't work, please try again.") } else { tr("Kept in memory for this session only, never saved to disk.") };
            ui.painter().text(Pos2::new(x0, y), Align2::LEFT_TOP, note, font(12.0), if retry { theme.danger } else { theme.text_faint });
            let b = Rect::from_min_size(Pos2::new(card.right() - 150.0, card.bottom() - 60.0), Vec2::new(122.0, 36.0));
            if form_qa_enabled(){mark("auth-footer",b);}
            go |= widgets::button_ex(ui, b, Id::new("auth-go"), tr("Connect"), Some(Icon::Bolt), BtnStyle::Primary, &theme, !secret.is_empty()).clicked();
            let c = Rect::from_min_size(Pos2::new(card.right() - 260.0, card.bottom() - 60.0), Vec2::new(100.0, 36.0));
            close |= widgets::button(ui, c, Id::new("auth-cancel"), tr("Cancel"), None, BtnStyle::Ghost, &theme).clicked();
        });
        if go && !secret.is_empty() {
            assert!(!form_qa_enabled(),"form QA must not authenticate");
            crate::scan::remote::set_secret(&host, secret);
            self.modal = None;
            self.start_session(Target::Ssh { host, path });
            return None;
        }
        if close || bd {
            self.ssh_tried.remove(&host);
            None
        } else {
            Some(Modal::SshAuth { host, path, secret, retry })
        }
    }

    /// macOS: how to give Full Disk Access, so the scan doesn't stop at a
    /// permission prompt for every protected folder. "Scan without it" goes
    /// on as before, prompts included.
    #[cfg(target_os = "macos")]
    fn full_disk_access_modal(&mut self, ctx: &egui::Context, target: Target, mut checked: Option<Instant>) -> Option<Modal> {
        let theme = self.theme.clone();
        // turning it on can take effect without a relaunch: keep checking
        if checked.is_some_and(|t| t.elapsed() > std::time::Duration::from_secs(3)) {
            checked = Some(Instant::now());
            if super::macos::disk_access() == super::macos::DiskAccess::Allowed {
                self.toasts.push(tr("Protected folders are accessible").into(), theme.accent);
                self.begin_session(target);
                return None;
            }
        }
        if checked.is_some() { ctx.request_repaint_after(std::time::Duration::from_secs(3)); }
        let (mut open, mut skip, mut close) = (false, false, false);
        let qa = dialog_qa_enabled();
        let bd = modal_frame(ctx, self.modal_opened, Vec2::new(620.0, 500.0), &theme, |ui, card| {
            let t = tr("Check SquirrelDisk disk access");
            title(ui, card, t, None, &theme);
            if qa {
                mark("fda-card", card);
                let title_g = ui.painter().layout_no_wrap(t.to_string(), display(19.0), theme.text);
                mark("fda-title", Rect::from_min_size(card.left_top() + Vec2::new(28.0, 26.0), title_g.size()));
            }
            close = close_button(ui, card, &theme);
            let x0 = card.left() + 28.0;
            let w = card.width() - 56.0;
            let open_label = tr("Open System Settings");
            let skip_label = tr("Scan without it");
            let ow = (ui.painter().layout_no_wrap(open_label.to_string(), bold(13.0), theme.text).size().x + 54.0).max(170.0).min(w);
            let sw = (ui.painter().layout_no_wrap(skip_label.to_string(), bold(13.0), theme.text).size().x + 32.0).max(130.0).min(w);
            let stacked = ow + sw + 12.0 > w;
            let b = Rect::from_min_size(Pos2::new(card.right() - 28.0 - ow, card.bottom() - 60.0), Vec2::new(ow, 36.0));
            let s = if stacked {
                Rect::from_min_size(Pos2::new(card.right() - 28.0 - sw, b.top() - 44.0), Vec2::new(sw, 36.0))
            } else {
                Rect::from_min_size(Pos2::new(b.left() - 12.0 - sw, b.top()), Vec2::new(sw, 36.0))
            };
            let body = Rect::from_min_max(Pos2::new(x0, card.top() + 70.0), Pos2::new(x0 + w, s.top().min(b.top()) - 12.0));
            if qa { mark("fda-body", body); }
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.set_clip_rect(body.intersect(ui.clip_rect()));
                egui::ScrollArea::vertical().id_salt("fda-details").max_height(body.height()).auto_shrink([false, false]).show(ui, |ui| {
                    let w = ui.available_width().min(body.width() - 12.0);
                    let x0 = ui.cursor().min.x;
                    let start_y = ui.cursor().min.y;
                    let mut y = start_y;
                    let measured = |ui: &Ui, key: &str, pos: Pos2, width: f32, text: &str, font: egui::FontId, color: Color32| {
                        let g = ui.painter().layout(text.to_string(), font, color, width);
                        let size = g.size();
                        if qa { mark(key, Rect::from_min_size(pos, size)); }
                        ui.painter().galley(pos, g, color);
                        size.y
                    };
                    let intro = tr("macOS denied access to protected folders in this process. If access is already enabled, quit and reopen SquirrelDisk. You can also scan accessible folders now.");
                    y += measured(ui, "fda-intro", Pos2::new(x0, y), w, intro, font(13.0), theme.text_dim) + 20.0;
                    let steps = [
                        tr("Click Open System Settings below."),
                        tr("In the Full Disk Access list, turn on SquirrelDisk. If it isn't there, click + and choose it from Applications."),
                        tr("If macOS asks, choose Quit & Reopen, then start the scan again."),
                    ];
                    for (k, step) in steps.iter().enumerate() {
                        let c = Pos2::new(x0 + 11.0, y + 10.0);
                        ui.painter().circle_filled(c, 11.0, theme.accent);
                        ui.painter().text(c, Align2::CENTER_CENTER, (k + 1).to_string(), bold(12.0), Color32::WHITE);
                        y += measured(ui, &format!("fda-step-{k}"), Pos2::new(x0 + 34.0, y + 1.0), w - 34.0, step, font(13.0), theme.text).max(22.0) + 14.0;
                    }
                    let note = tr("Inaccessible folders are skipped. This reminder is shown at most once per launch.");
                    y += measured(ui, "fda-note", Pos2::new(x0, y + 4.0), w, note, font(12.0), theme.text_faint) + 8.0;
                    ui.advance_cursor_after_rect(Rect::from_min_max(Pos2::new(x0, start_y), Pos2::new(x0 + w, y)));
                });
            });
            if qa {
                mark("fda-open", b);
                mark("fda-skip", s);
                let og = ui.painter().layout_no_wrap(open_label.to_string(), bold(13.0), theme.text);
                let sg = ui.painter().layout_no_wrap(skip_label.to_string(), bold(13.0), theme.text);
                mark("fda-open-text", Rect::from_center_size(b.center() + Vec2::new(11.0, 0.0), og.size()));
                mark("fda-skip-text", Rect::from_center_size(s.center(), sg.size()));
            }
            open = widgets::button(ui, b, Id::new("fda-open"), open_label, Some(Icon::Gear), BtnStyle::Primary, &theme).clicked();
            skip = widgets::button(ui, s, Id::new("fda-skip"), skip_label, None, BtnStyle::Ghost, &theme).clicked();
        });
        if open && !crate::scan::demo::enabled() {
            super::macos::open_full_disk_access_settings();
            checked = Some(Instant::now());
        }
        if skip {
            self.toasts.push(tr("Inaccessible folders are skipped.").into(), theme.warn);
            self.begin_session(target);
            return None;
        }
        if close || bd {
            None
        } else {
            Some(Modal::FullDiskAccess { target, checked })
        }
    }

    fn error_modal(&mut self, ctx: &egui::Context, t: String, message: String) -> Option<Modal> {
        let theme = self.theme.clone();
        let mut close = false;
        let bd = modal_frame(ctx, self.modal_opened, Vec2::new(460.0, 220.0), &theme, |ui, card| {
            title(ui, card, &t, None, &theme);
            let body = Rect::from_min_max(card.left_top() + Vec2::new(28.0,66.0), card.right_bottom()-Vec2::new(28.0,72.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.set_clip_rect(body.intersect(ui.clip_rect()));
                egui::ScrollArea::vertical().id_salt("error-details").max_height(body.height()).auto_shrink([false,false]).show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&message).font(font(13.0)).color(theme.text_dim)).wrap());
                });
            });
            let b = Rect::from_min_size(Pos2::new(card.right() - 128.0, card.bottom() - 60.0), Vec2::new(100.0, 36.0));
            close = widgets::button(ui, b, Id::new("err-ok"), tr("OK"), None, BtnStyle::Primary, &theme).clicked();
        });
        if close || bd { None } else { Some(Modal::Error { title: t, message }) }
    }

    fn settings_modal(&mut self, ctx: &egui::Context) -> Option<Modal> {
        let theme = self.theme.clone();
        let themes = self.themes.clone();
        let mut close = false;
        let mut new_theme: Option<String> = None;
        let mut s = self.settings.clone();
        let gl_error = self.gl_error.clone();
        let mut picker = self.lang_picker;
        let mut lang_btn = Rect::NOTHING;
        let mut new_lang: Option<String> = None;
        let mut scroll = self.settings_scroll;
        let mut content_h = self.settings_content_h;
        let bd = modal_frame(ctx, self.modal_opened, Vec2::new(620.0, 760.0), &theme, |ui, card| {
            title(ui, card, tr("Settings"), Some(tr("Appearance, sounds and behaviour.")), &theme);
            close = close_button(ui, card, &theme);
            let x0 = card.left() + 28.0;
            let w = card.width() - 56.0;
            // Scrollable middle: title and footer stay put.
            let body = Rect::from_min_max(Pos2::new(card.left(), card.top() + 88.0), Pos2::new(card.right(), card.bottom() - 66.0));
            let max_scroll = (content_h - body.height()).max(0.0);
            if ui.rect_contains_pointer(body) {
                scroll -= ui.input(|i| i.smooth_scroll_delta.y);
            }
            scroll = scroll.clamp(0.0, max_scroll);
            let mut end_y = 0.0;
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.set_clip_rect(body.intersect(ui.clip_rect()));
                let top = body.top() + 8.0 - scroll;
                let mut y = top;
                ui.painter().text(Pos2::new(x0, y), Align2::LEFT_TOP, tr("THEME"), bold(11.0), theme.text_faint);
                y += 20.0;
                let cols = 4;
                let gap = 10.0;
                let tw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
                let th = 76.0;
                for (k, t) in themes.iter().enumerate() {
                    let r = Rect::from_min_size(Pos2::new(x0 + (k % cols) as f32 * (tw + gap), y + (k / cols) as f32 * (th + gap)), Vec2::new(tw, th));
                    mark(format!("theme:{}", t.name), r);
                    if theme_swatch(ui, r, t, t.name == theme.name, self.time).clicked() {
                        new_theme = Some(t.name.to_string());
                    }
                }
                y += ((themes.len() + cols - 1) / cols) as f32 * (th + gap) + 12.0;

                // language
                let (lb, row_h) = setting_row(ui, "language", x0, y, w, 220.0, 32.0, tr("Language"), tr("Automatic follows your system language"), &theme);
                let current = if s.language == "auto" {
                    trf("Automatic ({language})", &[("language", &crate::i18n::lang(crate::i18n::current()).native)])
                } else {
                    crate::i18n::lang(&s.language).native.to_string()
                };
                lang_btn = lb;
                if widgets::select(ui, lb, Id::new("lang-btn"), &current, picker, &theme).clicked() {
                    picker = !picker;
                }
                y += row_h;

                // chart style: sunburst or treemap
                let (controls, row_h) = setting_row(ui, "chart-style", x0, y, w, 220.0, 32.0, tr("Chart style"), tr("Rings (sunburst) or nested boxes (treemap)"), &theme);
                let cw = (controls.width() - 4.0) / 2.0;
                for (k, (value, label)) in [("sunburst", tr("Sunburst")), ("treemap", tr("Treemap"))].into_iter().enumerate() {
                    let r = Rect::from_min_size(Pos2::new(controls.left() + k as f32 * (cw+4.0), controls.top()), Vec2::new(cw, 32.0));
                    let style = if s.chart_style == value { BtnStyle::Primary } else { BtnStyle::Subtle };
                    if widgets::button(ui, r, Id::new(("chart-style", k)), label, None, style, &theme).clicked() {
                        s.chart_style = value.to_string();
                    }
                }
                y += row_h;

                let rows: [(&str, &str, u8); 4] = [
                    (tr("Sound effects"), tr("Plops, crunches and a little fanfare"), 0),
                    (tr("Shader effects"), tr("GPU-rendered, anti-aliased segments (turn off on very old GPUs)"), 1),
                    (tr("Watch for changes"), tr("Update the chart when files change on disk"), 2),
                    (tr("Stripe what can be cleaned"), tr("Caches, logs and leftovers that apps make again"), 7),
                ];
                for (label, sub, k) in rows {
                    let (tgl, row_h) = setting_row(ui, &format!("toggle-{k}"), x0, y, w, 44.0, 26.0, label, sub, &theme);
                    let v = match k {
                        0 => &mut s.sound,
                        1 => &mut s.shader_fx,
                        2 => &mut s.watch_fs,
                        _ => &mut s.cleanup_stripes,
                    };
                    widgets::toggle(ui, tgl, Id::new(("set-toggle", k)), v, &theme);
                    y += row_h;
                }
                let (sr,row_h) = setting_row(ui, "depth", x0, y, w, 200.0, 28.0, tr("Chart depth"), &trf("{rings} rings — fewer is faster on old machines", &[("rings", &s.rings)]), &theme);
                widgets::stepper(ui, sr, Id::new("rings"), &mut s.rings, 3, 9, &theme);
                y += row_h;

                // system integration: the folder menu and the terminal command
                let folder_menu = if cfg!(target_os = "macos") {
                    tr("Adds “Scan with SquirrelDisk” to Quick Actions when you right-click a folder in Finder")
                } else if cfg!(windows) {
                    tr("Adds “Scan with SquirrelDisk” when you right-click a folder (under “Show more options” on Windows 11)")
                } else {
                    tr("Adds “Scan with SquirrelDisk” to your file manager, or to its “Open with” menu")
                };
                let (tgl,row_h) = setting_row(ui, "folder-menu", x0, y, w, 44.0, 26.0, tr("Folder menu"), folder_menu, &theme);
                widgets::toggle(ui, tgl, Id::new("set-folder-menu"), &mut s.folder_menu, &theme);
                y += row_h;

                use super::integration::Cli;
                let status = super::integration::cli_status();
                let installing = self.cli_job.is_some();
                let sub = match &status {
                    Cli::Installed(link) if !cfg!(target_os = "linux") || super::integration::cli_on_path(link) => trf("Type {command} in a terminal", &[("command", &"squirreldisk scan <folder>")]),
                    Cli::Installed(link) => trf("Linked at {path}, but that folder isn't on your PATH", &[("path", &link.display())]),
                    Cli::Missing(_) => trf("Scan folders from a terminal, without the window: {command}", &[("command", &"squirreldisk scan <folder>")]),
                    Cli::Taken(link) => trf("{path} already belongs to another program", &[("path", &link.display())]),
                    Cli::Unavailable(why) => why.clone(),
                };
                let missing = matches!(status, Cli::Missing(_));
                let (b,row_h) = setting_row(ui, "cli", x0, y, w, if missing {116.0} else {0.0}, 32.0, tr("Command-line tool"), &sub, &theme);
                if missing {
                    let label = if installing { tr("Installing…") } else { tr("Install") };
                    if widgets::button_ex(ui, b, Id::new("cli-install"), label, None, BtnStyle::Subtle, &theme, !installing).clicked() {
                        let job = Arc::new(Mutex::new(None));
                        let (slot, ctx) = (job.clone(), ui.ctx().clone());
                        std::thread::spawn(move || {
                            *slot.lock().unwrap() = Some(super::integration::install_cli(false));
                            ctx.request_repaint();
                        });
                        self.cli_job = Some(job);
                    }
                }
                y += row_h;

                // the legal notice the AGPL asks every interactive interface to show
                y += 6.0;
                ui.painter().line_segment([Pos2::new(x0, y), Pos2::new(x0 + w, y)], Stroke::new(1.0, with_alpha(theme.stroke, 0.5)));
                y += 14.0;
                let notice = format!("SquirrelDisk © 2023–{} Adileo Barone. {}", current_year(), tr("Free software under the GNU AGPL 3.0, distributed without warranty. Back up important files before deleting them."));
                y += wrapped(ui, Pos2::new(x0, y), w, &notice, font(11.5), theme.text_faint) + 6.0;
                let link = tr("Read the license");
                let lw = ui.painter().layout_no_wrap(link.to_string(), font(11.5), theme.text).size().x;
                let lr = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(lw, 16.0));
                let lresp = ui.interact(lr, Id::new("license-link"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let lc = if lresp.hovered() { theme.text } else { theme.text_dim };
                ui.painter().text(lr.left_top(), Align2::LEFT_TOP, link, font(11.5), lc);
                ui.painter().line_segment([Pos2::new(lr.left(), lr.bottom()), Pos2::new(lr.right(), lr.bottom())], Stroke::new(1.0, with_alpha(lc, 0.6)));
                if lresp.clicked() {
                    super::app::os_open("https://github.com/adileo/squirreldisk/blob/main/LICENSE", false);
                }
                y += 22.0;

                end_y = y - top + 16.0;
            });
            content_h = end_y;
            let max_scroll = (content_h - body.height()).max(0.0);
            let clamped = scroll.clamp(0.0,max_scroll);
            if clamped != scroll { scroll = clamped; ui.ctx().request_repaint(); }
            if max_scroll > 0.0 {
                // soft fades hint that there is more
                let p = ui.painter();
                let bg = lerp_color(theme.surface, theme.bg_top, 0.3);
                if scroll > 1.0 {
                    let r = Rect::from_min_size(body.left_top(), Vec2::new(body.width() - 14.0, 18.0));
                    widgets::vgradient(p, r, bg, with_alpha(bg, 0.0));
                }
                if scroll < max_scroll - 1.0 {
                    let r = Rect::from_min_max(Pos2::new(body.left(), body.bottom() - 18.0), Pos2::new(body.right() - 14.0, body.bottom()));
                    widgets::vgradient(p, r, with_alpha(bg, 0.0), bg);
                }
                // custom scrollbar
                let track = Rect::from_min_max(Pos2::new(card.right() - 11.0, body.top() + 4.0), Pos2::new(card.right() - 6.0, body.bottom() - 4.0));
                let thumb_h = (track.height() * body.height() / content_h).max(28.0);
                let t = scroll / max_scroll;
                let thumb = Rect::from_min_size(Pos2::new(track.left(), track.top() + (track.height() - thumb_h) * t), Vec2::new(track.width(), thumb_h));
                let resp = ui.interact(thumb.expand2(Vec2::new(4.0, 0.0)), Id::new("settings-scroll"), Sense::drag());
                if resp.dragged() {
                    scroll = (scroll + resp.drag_delta().y * max_scroll / (track.height() - thumb_h).max(1.0)).clamp(0.0, max_scroll);
                }
                let h = ui.ctx().animate_bool_with_time(Id::new("settings-scroll-h"), resp.hovered() || resp.dragged(), 0.12);
                let p = ui.painter();
                p.rect_filled(track, widgets::cr(3.0), with_alpha(theme.stroke, 0.35));
                p.rect_filled(thumb, widgets::cr(3.0), lerp_color(with_alpha(theme.text_faint, 0.8), theme.text_dim, h));
            }
            let y = card.bottom() - 62.0;
            let p = ui.painter();
            p.line_segment([Pos2::new(x0, y), Pos2::new(x0 + w, y)], Stroke::new(1.0, with_alpha(theme.stroke, 0.7)));
            let mut line = format!("SquirrelDisk {}", env!("CARGO_PKG_VERSION"));
            if let Some(e) = &gl_error {
                line = format!("{line}  ·  {}", trf("CPU renderer ({reason})", &[("reason", e)]));
            }
            let line = widgets::truncate(p, &line, &font(12.0), w);
            p.text(Pos2::new(x0, y + 26.0), Align2::LEFT_CENTER, line, font(12.0), theme.text_dim);
            if picker {
                // grid of languages drawn over the settings card
                let cols = 3;
                let (cw, ch) = ((w - 16.0) / cols as f32, 30.0);
                let n = crate::i18n::LANGS.len() + 1;
                let rows_n = n.div_ceil(cols);
                let pr = Rect::from_min_size(Pos2::new(x0, card.top() + 90.0), Vec2::new(w, rows_n as f32 * ch + 56.0));
                // a click anywhere else closes the picker
                if ui.input(|i| i.pointer.any_pressed()) {
                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                        if !pr.contains(pos) && !lang_btn.contains(pos) {
                            picker = false;
                        }
                    }
                }
                let p = ui.painter();
                widgets::shadow(p, pr, 12.0, 1.2, &theme);
                p.rect_filled(pr, widgets::cr(12.0), theme.surface_hi);
                p.rect_stroke(pr, widgets::cr(12.0), Stroke::new(1.0, theme.stroke), egui::StrokeKind::Inside);
                p.text(pr.left_top() + Vec2::new(14.0, 20.0), Align2::LEFT_CENTER, tr("Language"), bold(13.0), theme.text);
                let codes: Vec<(&str, String)> = std::iter::once(("auto", tr("Automatic").to_string()))
                    .chain(crate::i18n::LANGS.iter().map(|l| (l.code, l.native.to_string())))
                    .collect();
                for (k, (code, name)) in codes.iter().enumerate() {
                    let cell = Rect::from_min_size(
                        Pos2::new(pr.left() + 8.0 + (k % cols) as f32 * cw, pr.top() + 40.0 + (k / cols) as f32 * ch),
                        Vec2::new(cw - 4.0, ch - 4.0),
                    );
                    let id = Id::new(("lang", *code));
                    let resp = ui.interact(cell, id, Sense::click());
                    let selected = s.language == *code;
                    let h = ui.ctx().animate_bool_with_time(id, resp.hovered(), 0.08);
                    let p = ui.painter();
                    let fill = if selected { with_alpha(theme.accent, 0.35) } else { with_alpha(theme.surface, h) };
                    p.rect_filled(cell, widgets::cr(6.0), fill);
                    let label = widgets::truncate(p, name, &font(13.0), cell.width()-20.0);
                    p.text(Pos2::new(cell.left() + 10.0, cell.center().y), Align2::LEFT_CENTER, &label, font(13.0), theme.text);
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        new_lang = Some(code.to_string());
                        picker = false;
                    }
                }
            }
        });
        if picker != self.lang_picker {
            // native names need every script's font while the picker is open
            crate::ui::app::install_fonts(ctx, crate::i18n::current(), picker);
        }
        self.lang_picker = picker;
        self.settings_scroll = scroll;
        self.settings_content_h = content_h;
        if let Some(code) = new_lang {
            s.language = code.clone();
            self.set_language(ctx, &code);
            self.sfx(Sfx::Blip);
        }
        if s.sound && !self.settings.sound {
            self.settings.sound = true;
            self.sfx(Sfx::Plop);
        }
        let rings_changed = s.rings != self.settings.rings;
        if rings_changed {
            self.sfx(Sfx::Blip);
        }
        if let Some(n) = new_theme {
            s.theme = n.clone();
            self.theme = super::theme::by_name(&n);
            self.sfx(Sfx::Blip);
        }
        if s.folder_menu != self.settings.folder_menu {
            if let Err(e) = super::integration::set_folder_menu(s.folder_menu) {
                s.folder_menu = self.settings.folder_menu;
                self.toasts.push(e, self.theme.danger);
            }
        }
        if let Some(Some(done)) = self.cli_job.as_ref().map(|j| j.lock().unwrap().take()) {
            self.cli_job = None;
            if let Err(e) = done {
                self.toasts.push(trf("Couldn't install the command: {error}", &[("error", &e)]), self.theme.danger);
            }
        }
        if !s.sound {
            if let Some(snd) = self.sounds.as_mut() {
                snd.close();
            }
        }
        let changed = serde_json::to_string(&s).ok() != serde_json::to_string(&self.settings).ok();
        self.settings = s;
        if changed {
            self.settings.save();
        }
        if close || bd { None } else { Some(Modal::Settings) }
    }

    fn ssh_modal(&mut self, ctx: &egui::Context, mut host: String, mut path: String) -> Option<Modal> {
        let theme = self.theme.clone();
        let mut close = false;
        let mut go = false;
        let mut hosts: Vec<String> = self.settings.ssh_history.clone();
        for h in &self.ssh_hosts {
            if !hosts.contains(h) {
                hosts.push(h.clone());
            }
        }
        let bd = modal_frame(ctx, self.modal_opened, Vec2::new(560.0, 420.0), &theme, |ui, card| {
            title(ui, card, tr("Scan a remote server"), Some(tr("Over SSH, using your keys and ~/.ssh/config.")), &theme);
            close = close_button(ui, card, &theme);
            let x0 = card.left() + 28.0;
            let w = card.width() - 56.0;
            let mut y = card.top() + 96.0;
            let p = ui.painter();
            p.text(Pos2::new(x0, y), Align2::LEFT_TOP, tr("HOST"), bold(11.0), theme.text_faint);
            y += 18.0;
            let r = widgets::text_input(ui, Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, 38.0)), Id::new("ssh-host"), &mut host, "user@server.example.com", &theme);
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                go = true;
            }
            y += 46.0;
            // host chips
            let mut x = x0;
            for h in hosts.iter().take(8) {
                let wch = ui.painter().layout_no_wrap(h.clone(), font(12.0), Color32::WHITE).size().x + 20.0;
                if x + wch > x0 + w {
                    break;
                }
                let cr_ = Rect::from_min_size(Pos2::new(x, y), Vec2::new(wch, 26.0));
                let id = Id::new(("chip", h));
                let resp = ui.interact(cr_, id, Sense::click());
                let hh = ui.ctx().animate_bool_with_time(id, resp.hovered() || &host == h, 0.1);
                ui.painter().rect_filled(cr_, cr(6.0), lerp_color(theme.surface_hi, with_alpha(theme.accent, 0.5), hh));
                ui.painter().text(cr_.center(), Align2::CENTER_CENTER, h, font(12.0), theme.text);
                if resp.clicked() {
                    host = h.clone();
                }
                x += wch + 6.0;
            }
            if !hosts.is_empty() {
                y += 36.0;
            }
            ui.painter().text(Pos2::new(x0, y), Align2::LEFT_TOP, tr("PATH"), bold(11.0), theme.text_faint);
            y += 18.0;
            widgets::text_input(ui, Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, 38.0)), Id::new("ssh-path"), &mut path, "/", &theme);
            y += 50.0;
            let note = tr("SquirrelDisk installs a tiny agent in ~/.cache/squirreldisk on the server when possible, otherwise it uses find or du. If your key has a passphrase, you'll be asked for it.");
            let nr = Rect::from_min_max(Pos2::new(x0,y), Pos2::new(x0+w,card.bottom()-72.0));
            if nr.height()>0.0 {
                ui.scope_builder(egui::UiBuilder::new().max_rect(nr), |ui| {
                    ui.set_clip_rect(nr.intersect(ui.clip_rect()));
                    egui::ScrollArea::vertical().id_salt("ssh-note").max_height(nr.height()).show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(note).font(font(11.5)).color(theme.text_faint)).wrap());
                    });
                });
            }
            let b = Rect::from_min_size(Pos2::new(card.right() - 150.0, card.bottom() - 60.0), Vec2::new(122.0, 36.0));
            if form_qa_enabled(){mark("ssh-footer",b);}
            go |= widgets::button_ex(ui, b, Id::new("ssh-go"), tr("Connect"), Some(Icon::Bolt), BtnStyle::Primary, &theme, !host.trim().is_empty()).clicked();
            let c = Rect::from_min_size(Pos2::new(card.right() - 260.0, card.bottom() - 60.0), Vec2::new(100.0, 36.0));
            close |= widgets::button(ui, c, Id::new("ssh-cancel"), tr("Cancel"), None, BtnStyle::Ghost, &theme).clicked();
        });
        if go && !host.trim().is_empty() {
            assert!(!form_qa_enabled(),"form QA must not connect to SSH");
            let h = host.trim().to_string();
            self.settings.ssh_history.retain(|x| x != &h);
            self.settings.ssh_history.insert(0, h.clone());
            self.settings.ssh_history.truncate(10);
            self.settings.save();
            let p = if path.trim().is_empty() { "/".to_string() } else { path.trim().to_string() };
            self.modal = None;
            self.start_session(Target::Ssh { host: h, path: p });
            return None;
        }
        if close || bd { None } else { Some(Modal::Ssh { host, path }) }
    }

    #[allow(clippy::too_many_arguments)]
    fn confirm_delete_modal(
        &mut self,
        ctx: &egui::Context,
        session: usize,
        items: Vec<super::app::DeleteItem>,
        mut mode: usize,
        mut backup_folder: String,
        mut backup_remote: String,
        mut ack: bool,
        mut secure: bool,
    ) -> Option<Modal> {
        let theme = self.theme.clone();
        let Some(s) = self.sessions.get(session) else { return None };
        let local = s.source().is_local();
        let has_rclone = matches!(*self.rclone.lock().unwrap(), super::app::RcloneState::Ready(_));
        let ok_items: Vec<&super::app::DeleteItem> = items.iter().filter(|i| !i.verdict.is_forbidden()).collect();
        let total: u64 = ok_items.iter().map(|i| i.size).sum();
        let caution = items.iter().any(|i| matches!(i.verdict, Verdict::Caution(_)));
        let mut close = false;
        let mut confirm = false;
        let mut browse = false;
        let qa = dialog_qa_enabled();
        const REVIEW_PAGE:usize=5;
        let review_id=Id::new(("delete-review",self.modal_opened));
        let review_pages=items.len().div_ceil(REVIEW_PAGE).max(1);
        let mut review_page=ctx.data_mut(|d|d.get_temp::<usize>(review_id).unwrap_or(0)).min(review_pages-1);
        // The footer remains visible at the minimum window size; the details
        // scroll rather than sharing fixed coordinates with the action buttons.
        let bd = modal_frame(ctx, self.modal_opened, Vec2::new(720.0, 760.0), &theme, |ui, card| {
            let n = ok_items.len();
            let t = if n == 1 { tr("Delete 1 item?").to_string() } else { trf("Delete {count} items?", &[("count", &n)]) };
            title(ui, card, &t, Some(&trf("{size} will be freed", &[("size", &fmt_size(total))])), &theme);
            close = close_button(ui, card, &theme);
            let x0 = card.left() + 28.0;
            let w = card.width() - 56.0;
            let ack_label = tr("I know some items are app or system data and want to delete them anyway");
            let ack_h = if caution { widgets::checkbox_height(ui.painter(), w, ack_label) + 8.0 } else { 0.0 };
            let warn_label = tr("Deleted files can't be recovered, not even from the Trash. Keep a backup of anything you may need.");
            let warning_h = if mode == 1 {
                (ui.painter().layout(warn_label.to_string(), font(11.5), theme.text, w - 46.0).size().y + 16.0).max(36.0) + 8.0
            } else { 0.0 };
            let footer_top = card.bottom() - 70.0 - ack_h - warning_h;
            let body = Rect::from_min_max(Pos2::new(x0, card.top() + 88.0), Pos2::new(x0 + w, footer_top - 8.0));
            // Evaluate the selected mode once for this frame; changes take
            // effect next frame, so unrendered controls cannot be activated.
            let selected = mode;
            let show_secure = selected == 1 && local;
            if qa { mark("delete-card", card); mark("delete-body", body); }
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.set_clip_rect(body.intersect(ui.clip_rect()));
                egui::ScrollArea::vertical().id_salt("delete-details").max_height(body.height()).auto_shrink([false, false]).show(ui, |ui| {
                    let w = ui.available_width().min(body.width() - 12.0);
                    let x0 = ui.cursor().min.x;
                    let start_y = ui.cursor().min.y;
                    let mut y = start_y;
                    // Review every selected path without allocating widgets
                    // for an arbitrarily large cleanup. The pager is at the
                    // beginning of the scroll body, not hidden below long names.
                    if review_pages>1 {
                        let prev=Rect::from_min_size(Pos2::new(x0,y),Vec2::new(104.0,26.0));
                        let next=Rect::from_min_size(Pos2::new(x0+w-104.0,y),Vec2::new(104.0,26.0));
                        if widgets::button_ex(ui,prev,review_id.with("prev"),tr("Previous"),None,BtnStyle::Subtle,&theme,review_page>0).clicked(){review_page-=1;}
                        if widgets::button_ex(ui,next,review_id.with("next"),tr("Next"),None,BtnStyle::Subtle,&theme,review_page+1<review_pages).clicked(){review_page+=1;}
                        ui.ctx().data_mut(|d|d.insert_temp(review_id,review_page));
                        ui.painter().text(Pos2::new(x0+w/2.0,y+13.0),Align2::CENTER_CENTER,format!("{} / {}",review_page+1,review_pages),font(12.0),theme.text_dim);
                        if qa{mark("delete-review-next",next);mark(format!("delete-review-page-{review_page}"),next);}
                        y+=34.0;
                    }
                    // All warnings and full paths are wrapped, including long
                    // path components; no ellipsis hides a safety warning.
                    for it in items.iter().skip(review_page*REVIEW_PAGE).take(REVIEW_PAGE) {
                        let p = ui.painter();
                        let (icon, col, note) = match &it.verdict {
                            Verdict::Ok => (Icon::Check, theme.ok, None),
                            Verdict::Caution(why) => (Icon::Warning, theme.warn, Some(tr_reason(why))),
                            Verdict::Forbidden(why) => (Icon::Shield, theme.danger, Some(trf("protected, will be skipped: {reason}", &[("reason", &tr_reason(why))]))),
                        };
                        let lw = (w - 130.0).max(1.0);
                        let name = p.layout(it.name.clone(), bold(12.5), theme.text, lw);
                        let path = p.layout(it.path.clone(), font(11.0), theme.text_faint, lw);
                        let note = note.map(|n| p.layout(n, font(11.0), col, lw));
                        let h = (name.size().y + path.size().y + note.as_ref().map_or(0.0, |g| g.size().y + 3.0) + 19.0).max(44.0);
                        let r = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, h));
                        p.rect_filled(r, cr(10.0), with_alpha(theme.bg_bottom, 0.45));
                        widgets::draw_icon(p, icon, Rect::from_center_size(Pos2::new(r.left() + 18.0, r.top() + 20.0), Vec2::splat(14.0)), col);
                        let mut ty = r.top() + 8.0;
                        let tx = r.left() + 36.0;
                        for (g, color) in [(name, theme.text), (path, theme.text_faint)] {
                            let gh = g.size().y;
                            p.galley(Pos2::new(tx, ty), g, color);
                            ty += gh + 2.0;
                        }
                        if let Some(note) = note { p.galley(Pos2::new(tx, ty), note, col); }
                        p.text(Pos2::new(r.right() - 12.0, r.top() + 16.0), Align2::RIGHT_CENTER, fmt_size(it.size), bold(12.5), theme.text_dim);
                        y += h + 6.0;
                    }
                    y += 8.0;
                    let gap = 10.0;
                    let cw = (w - gap) / 2.0;
                    let modes = [
                        (tr("Move to Trash"), tr("Recoverable from the system trash"), Icon::Trash, local),
                        (tr("Delete permanently"), tr("Frees space now, no undo"), Icon::Bolt, true),
                        (tr("Back up, then delete"), tr("Copy to a folder (e.g. external disk)"), Icon::External, true),
                        (tr("Cloud backup, then delete"), if has_rclone { tr("Upload with rclone first") } else { tr("Needs rclone") }, Icon::Cloud, local && has_rclone),
                    ];
                    for row in 0..2 {
                        let h = (row*2..row*2+2).map(|k| widgets::choice_height(ui.painter(), cw, modes[k].0, modes[k].1)).fold(54.0_f32, f32::max);
                        for col in 0..2 {
                            let k = row*2+col;
                            let (tt, sub, icon, en) = modes[k];
                            let r = Rect::from_min_size(Pos2::new(x0 + col as f32 * (cw + gap), y), Vec2::new(cw, h));
                            mark(format!("mode-{k}"), r);
                            if qa {
                                let room = cw - 84.0;
                                let title = ui.painter().layout(tt.to_string(), bold(13.5), theme.text, room);
                                let subtitle_g = ui.painter().layout(sub.to_string(), font(11.5), theme.text_dim, room);
                                if title.size().x <= room + 1.0 && subtitle_g.size().x <= room + 1.0 && title.size().y + subtitle_g.size().y + 16.0 <= h + 1.0 {
                                    mark(format!("mode-{k}-fits"), r);
                                }
                            }
                            if widgets::wrapped_choice_card(ui, r, Id::new(("mode", k)), selected == k, tt, sub, icon, &theme, en).clicked() { mode = k; }
                        }
                        y += h + 10.0;
                    }
                    if selected == 2 {
                        let bw = (ui.painter().layout_no_wrap(tr("Browse…").to_string(), bold(13.0), theme.text).size().x + 54.0).max(110.0);
                        let r = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w - bw - 10.0, 38.0));
                        widgets::text_input(ui, r, Id::new("bk-folder"), &mut backup_folder, tr("Backup folder, e.g. /Volumes/External"), &theme);
                        let b = Rect::from_min_size(Pos2::new(r.right() + 10.0, y), Vec2::new(bw, 38.0));
                        browse = widgets::button(ui, b, Id::new("bk-browse"), tr("Browse…"), Some(Icon::Folder), BtnStyle::Subtle, &theme).clicked();
                        y += 46.0;
                        if !backup_folder.trim().is_empty() && !std::path::Path::new(backup_folder.trim()).is_dir() {
                            y += wrapped(ui, Pos2::new(x0, y), w, tr("Folder not found"), font(12.0), theme.danger) + 8.0;
                        }
                    } else if selected == 3 {
                        let r = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, 38.0));
                        widgets::text_input(ui, r, Id::new("bk-remote"), &mut backup_remote, "remote:bucket/backups", &theme);
                        y += 46.0;
                    }
                    if show_secure {
                        let label = tr("Secure erase: overwrite files before deleting them");
                        let h = widgets::checkbox_height(ui.painter(), w, label);
                        let r = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(w, h));
                        mark("secure", r);
                        widgets::wrapped_checkbox(ui, r, Id::new("secure"), &mut secure, label, &theme);
                        y += h;
                        let hint = tr("3 passes (DoD 5220.22-M). On SSDs and APFS some old data may survive: disk encryption protects it fully.");
                        y += wrapped(ui, Pos2::new(x0 + 28.0, y), w - 28.0, hint, font(11.0), theme.text_faint) + 8.0;
                    }
                    ui.advance_cursor_after_rect(Rect::from_min_max(Pos2::new(x0, start_y), Pos2::new(x0 + w, y)));
                });
            });
            if selected == 1 {
                let r = Rect::from_min_size(Pos2::new(x0, footer_top), Vec2::new(w, warning_h - 8.0));
                if qa { mark("delete-warning", r); }
                let g = ui.painter().layout(warn_label.to_string(), font(11.5), theme.text, w - 46.0);
                ui.painter().rect_filled(r, widgets::cr(8.0), with_alpha(theme.danger, 0.12));
                widgets::draw_icon(ui.painter(), Icon::Warning, Rect::from_center_size(Pos2::new(r.left() + 18.0, r.center().y), Vec2::splat(15.0)), theme.danger);
                ui.painter().galley(Pos2::new(r.left() + 34.0, r.center().y - g.size().y / 2.0), g, theme.text);
            }
            if caution {
                let r = Rect::from_min_size(Pos2::new(x0, footer_top + warning_h), Vec2::new(w, ack_h - 8.0));
                if qa {
                    mark("ack", r);
                    let g = ui.painter().layout(ack_label.to_string(), font(13.0), theme.text, w - 36.0);
                    mark("ack-text", Rect::from_min_size(Pos2::new(r.left() + 28.0, r.center().y - g.size().y / 2.0), g.size()));
                }
                widgets::wrapped_checkbox(ui, r, Id::new("ack"), &mut ack, ack_label, &theme);
            }
            let backup_ok = match selected {
                2 => !backup_folder.trim().is_empty() && std::path::Path::new(backup_folder.trim()).is_dir(),
                3 => backup_remote.contains(':'),
                _ => true,
            };
            let mode_available=match selected{0=>local,1|2=>true,3=>local && has_rclone,_=>false};
            let enabled = mode == selected && mode_available && !ok_items.is_empty() && backup_ok && (!caution || ack);
            let label = match selected {
                0 => tr("Move to Trash"),
                2 | 3 => tr("Back up & delete"),
                _ if secure && show_secure => tr("Securely erase"),
                _ => tr("Delete forever"),
            };
            let bw = (ui.painter().layout_no_wrap(label.to_string(), bold(13.0), theme.text).size().x + 54.0).max(168.0);
            let cw = (ui.painter().layout_no_wrap(tr("Cancel").to_string(), bold(13.0), theme.text).size().x + 32.0).max(100.0);
            let b = Rect::from_min_size(Pos2::new(card.right() - 28.0 - bw, card.bottom() - 60.0), Vec2::new(bw, 38.0));
            mark("del-go", b);
            if qa {
                let g = ui.painter().layout_no_wrap(label.to_string(), bold(13.0), theme.text);
                mark("del-go-text", Rect::from_center_size(b.center() + Vec2::new(11.0, 0.0), g.size()));
            }
            confirm = widgets::button_ex(ui, b, Id::new("del-go"), label, Some(Icon::Trash), BtnStyle::Danger, &theme, enabled).clicked();
            if qa && enabled { mark("del-go-enabled", b); }
            let c = Rect::from_min_size(Pos2::new(b.left() - 10.0 - cw, b.top()), Vec2::new(cw, 38.0));
            if qa { mark("del-cancel", c); }
            close |= widgets::button(ui, c, Id::new("del-cancel"), tr("Cancel"), None, BtnStyle::Ghost, &theme).clicked();
        });
        if browse {
            if let Some(p) = rfd::FileDialog::new().set_title(tr("Choose where to put the backup")).pick_folder() {
                backup_folder = p.to_string_lossy().into_owned();
            }
        }
        if confirm {
            let m = match mode {
                0 => Mode::Trash,
                2 => {
                    self.settings.backup_folder = Some(backup_folder.trim().to_string());
                    Mode::BackupFolder(backup_folder.trim().into())
                }
                3 => {
                    self.settings.backup_remote = Some(backup_remote.trim().to_string());
                    Mode::BackupRclone(backup_remote.trim().to_string())
                }
                _ if secure && local => Mode::SecureErase,
                _ => Mode::Permanent,
            };
            self.settings.save();
            self.start_delete(session, items, m);
            return None; // start_delete opened the progress modal
        }
        if close || bd {
            None
        } else {
            Some(Modal::ConfirmDelete { session, items, mode, backup_folder, backup_remote, ack, secure })
        }
    }

    fn deleting_modal(&mut self, ctx: &egui::Context, session: usize, mut finished_at: Option<Instant>) -> Option<Modal> {
        let theme = self.theme.clone();
        let Some(job) = self.sessions.get(session).and_then(|s| s.delete.clone()) else { return None };
        let finished = job.finished.load(Ordering::Relaxed);
        let errors = job.errors.lock().unwrap().clone();
        let items_done=job.done_items.load(Ordering::Relaxed);
        let items_total=job.total_items.load(Ordering::Relaxed);
        let outcome=RemovalOutcome::from(finished,job.cancel.load(Ordering::Relaxed),items_done,items_total,errors.len());
        if finished && finished_at.is_none() {
            finished_at = Some(Instant::now());
            let freed = job.freed.load(Ordering::Relaxed);
            if outcome==RemovalOutcome::Success && freed > 0 {
                self.sfx(Sfx::Success);
                let colors: Vec<Color32> = theme.wheel.iter().map(|c| Color32::from_rgb(c[0], c[1], c[2])).collect();
                self.particles.confetti(ctx.content_rect(), &colors);
            } else if outcome==RemovalOutcome::Problems {
                self.sfx(Sfx::Error);
            }
        }
        let frac = job.fraction();
        let freed = job.freed.load(Ordering::Relaxed);
        let total = job.total_bytes.load(Ordering::Relaxed);
        let phase = job.phase.lock().unwrap().clone();
        let current = job.current.lock().unwrap().clone();
        let backup = job.backup_location.lock().unwrap().clone();
        let mut close = false;
        let mut cancel = false;
        let h = if errors.is_empty() {380.0}else{520.0};
        let time = self.time;
        modal_frame(ctx, self.modal_opened, Vec2::new(520.0, h), &theme, |ui, card| {
            let p = ui.painter();
            let c = Pos2::new(card.center().x, card.top() + 120.0);
            let disp = ui.ctx().animate_value_with_time(Id::new("del-frac"), if outcome==RemovalOutcome::Success {1.0}else{frac}, 0.25);
            // glowing ring
            widgets::glow(p, c, 110.0, with_alpha(outcome.color(&theme),0.18));
            p.circle_stroke(c, 70.0, Stroke::new(10.0, with_alpha(theme.bg_bottom, 0.8)));
            let n = 120;
            let seg = ((disp * n as f32) as usize).max(1);
            for i in 0..seg {
                let a0 = -TAU / 4.0 + TAU * i as f32 / n as f32;
                let a1 = -TAU / 4.0 + TAU * (i + 1) as f32 / n as f32;
                let col = lerp_color(theme.accent2, outcome.color(&theme), i as f32 / n as f32);
                p.line_segment([c + Vec2::angled(a0) * 70.0, c + Vec2::angled(a1) * 70.0], Stroke::new(10.0, col));
            }
            if !finished {
                let a = time as f32 * 3.0;
                p.circle_filled(c + Vec2::angled(a) * 86.0, 3.0, with_alpha(theme.danger, 0.8));
            }
            if finished {
                let icon=if outcome==RemovalOutcome::Success{Icon::Check}else{Icon::Warning};
                widgets::draw_icon(p,icon,Rect::from_center_size(c-Vec2::new(0.0,14.0),Vec2::splat(30.0)),outcome.color(&theme));
                let label=p.layout(outcome.label().to_string(),display(14.0),theme.text,126.0);
                let label_pos=c+Vec2::new(-label.size().x/2.0,15.0);
                if dialog_qa_enabled(){
                    mark(format!("delete-result-{}",outcome.key()),card);
                    mark("delete-result-label",Rect::from_min_size(label_pos,label.size()));
                }
                p.galley(label_pos,label,theme.text);
            } else {
                p.text(c - Vec2::new(0.0, 6.0), Align2::CENTER_CENTER, format!("{:.0}%", disp * 100.0), display(30.0), theme.text);
                p.text(c + Vec2::new(0.0, 22.0), Align2::CENTER_CENTER, format!("{items_done} / {items_total}"), font(12.0), theme.text_dim);
            }
            let mut y = card.top() + 222.0;
            let headline = if finished {
                trf("Freed {size}", &[("size", &fmt_size(freed))])
            } else {
                trf("{phase}… {freed} freed of {total}", &[("phase", &tr_phase(&phase)), ("freed", &fmt_size(freed)), ("total", &fmt_size(total / if backup.is_some() { 2 } else { 1 }))])
            };
            p.text(Pos2::new(card.center().x, y), Align2::CENTER_CENTER, headline, bold(15.0), theme.text);
            y += 24.0;
            let sub = if finished {
                backup.map(|b| if outcome==RemovalOutcome::Success {trf("Backup saved to {path}", &[("path",&b)])}
                    else {trf("Backup location (verify): {path}", &[("path",&b)])}).unwrap_or_else(|| {
                    if outcome==RemovalOutcome::Success{tr("The squirrel is pleased.").into()}else{outcome.label().into()}
                })
            } else {
                current.clone()
            };
            let short = widgets::truncate(p, &sub, &font(11.5), card.width() - 60.0);
            p.text(Pos2::new(card.center().x, y), Align2::CENTER_CENTER, &short, font(11.5), theme.text_faint);
            if short!=sub{
                ui.interact(Rect::from_center_size(Pos2::new(card.center().x,y),Vec2::new(card.width()-56.0,24.0)),
                    Id::new("delete-full-location"),Sense::hover()).on_hover_text(sub);
            }
            y += 24.0;
            if !errors.is_empty(){
                let r=Rect::from_min_max(Pos2::new(card.left()+28.0,y),Pos2::new(card.right()-28.0,card.bottom()-70.0));
                removal_error_details(ui,r,&errors,&theme,Id::new(("delete-errors",session,self.modal_opened)));
            }
            let b = Rect::from_min_size(Pos2::new(card.center().x - 60.0, card.bottom() - 58.0), Vec2::new(120.0, 38.0));
            if finished {
                if dialog_qa_enabled(){mark("delete-result-close",b);}
                close = widgets::button(ui, b, Id::new("del-close"), tr("Close"), None, BtnStyle::Primary, &theme).clicked();
            } else {
                cancel = widgets::button(ui, b, Id::new("del-stop"), tr("Stop"), Some(Icon::Close), BtnStyle::Subtle, &theme).clicked();
            }
        });
        if cancel {
            job.cancel.store(true, Ordering::Relaxed);
        }
        if close {
            if let Some(s) = self.sessions.get_mut(session) {
                s.delete = None;
            }
            return None;
        }
        Some(Modal::Deleting { session, finished_at })
    }
}

/// Mini preview of a theme: its background with a tiny sunburst.
fn theme_swatch(ui: &mut Ui, r: Rect, t: &Theme, selected: bool, time: f64) -> egui::Response {
    let id = Id::new(("swatch", t.name));
    let resp = ui.interact(r, id, Sense::click());
    let h = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
    let s = ui.ctx().animate_bool_with_time(id.with("s"), selected, 0.15);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    let rr = r.translate(Vec2::new(0.0, -2.0 * h));
    p.rect_filled(rr, cr(12.0), lerp_color(t.bg_top, t.bg_bottom, 0.5));
    let c = Pos2::new(rr.left() + 32.0, rr.top() + 30.0);
    let spin = if h > 0.0 { (time as f32 * 0.8) * h } else { 0.0 };
    let n = 10;
    for ring in 0..2 {
        let (r0, r1) = (7.0 + ring as f32 * 7.0, 13.0 + ring as f32 * 7.0);
        for i in 0..n {
            let a0 = spin + TAU * i as f32 / n as f32 + 0.03;
            let a1 = spin + TAU * (i + 1) as f32 / n as f32 - 0.03;
            let col = t.segment_color(i as f32 / n as f32, ring + 1, false);
            let mut pts = Vec::new();
            for k in 0..=6 {
                let a = a0 + (a1 - a0) * k as f32 / 6.0;
                pts.push(c + Vec2::angled(a) * r1);
            }
            for k in (0..=6).rev() {
                let a = a0 + (a1 - a0) * k as f32 / 6.0;
                pts.push(c + Vec2::angled(a) * r0);
            }
            // non-convex: draw as two triangles fan per step
            for k in 0..6 {
                let q = vec![pts[k], pts[k + 1], pts[13 - k - 1], pts[13 - k]];
                p.add(Shape::convex_polygon(q, col, Stroke::NONE));
            }
        }
    }
    p.circle_filled(c, 6.5, t.surface);
    // fake UI lines
    for k in 0..3 {
        let y = rr.top() + 18.0 + k as f32 * 10.0;
        p.rect_filled(Rect::from_min_size(Pos2::new(rr.left() + 62.0, y), Vec2::new(rr.width() - 76.0 - k as f32 * 8.0, 4.0)), cr(2.0), with_alpha(t.text_dim, 0.5));
    }
    p.text(Pos2::new(rr.left() + 10.0, rr.bottom() - 13.0), Align2::LEFT_CENTER, t.name, bold(11.5), t.text);
    p.rect_stroke(rr, cr(12.0), Stroke::new(1.0 + 1.5 * s, lerp_color(with_alpha(t.stroke, 0.8), t.accent, s.max(h * 0.5))), egui::StrokeKind::Inside);
    resp
}

/// This year, for the copyright line (from the clock, so it never goes stale).
fn current_year() -> i64 {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64 / 86_400).unwrap_or(0);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    yoe + era * 400 + if m <= 2 { 1 } else { 0 }
}

#[cfg(test)]
mod removal_outcome_tests {
    use super::RemovalOutcome as O;
    #[test]
    fn finished_is_not_success_after_error_or_cancel() {
        assert_eq!(O::from(false,false,1,3,0),O::Running);
        assert_eq!(O::from(true,false,3,3,0),O::Success);
        assert_eq!(O::from(true,false,3,3,1),O::Problems);
        assert_eq!(O::from(true,true,1,3,0),O::Stopped);
        assert_eq!(O::from(true,false,1,3,0),O::Problems);
        assert_eq!(O::from(true,true,3,3,0),O::Success); // late stop request
    }
}
