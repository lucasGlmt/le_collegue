use gpui::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, div, px,
};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName;
use jiff::ZonedDateTime;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use protocol::{Activity, ProjectAction};

use crate::i18n::tr;
use crate::labels;
use crate::theme::{self, Tint};

/// Who did what, day after day, in the order given. The paths of files are shown from
/// `folder`.
pub fn timeline(activities: &[Activity], folder: &str, cx: &App) -> impl IntoElement + use<> {
    let day = |activity: &Activity| activity.at.to_zoned_datetime(TimeZone::system()).date();
    let today = ZonedDateTime::now().date();
    let days = activities.chunk_by(|a, b| day(a) == day(b));
    let days: Vec<_> = days
        .map(|activities| one_day(day(&activities[0]), today, activities, folder, cx))
        .collect();
    v_flex()
        .debug_selector(|| "timeline".into())
        .gap_6()
        .children(days)
}

fn one_day(
    day: Date,
    today: Date,
    activities: &[Activity],
    folder: &str,
    cx: &App,
) -> impl IntoElement + use<> {
    let last = activities.len() - 1;
    let lines = activities.iter().enumerate();
    let lines: Vec<_> = lines
        .map(|(index, activity)| line(activity, index == last, folder, cx))
        .collect();
    v_flex()
        .child(
            div()
                .pb_3()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().muted_foreground)
                .child(labels::day(day, today)),
        )
        .children(lines)
}

fn line(activity: &Activity, is_last: bool, folder: &str, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (icon, tint) = look(&activity.action);
    let color = tint.map_or(theme.muted_foreground, |tint| theme::tint(tint, cx));
    let author = match (&activity.action, &activity.author) {
        // Not by the colleague who asked for it.
        (ProjectAction::Reviewed { .. }, _) => tr!("reviewer"),
        (_, Some(author)) => author.name.clone(),
        (_, None) => tr!("you"),
    };
    let (title, detail) = labels::project_action(&activity.action);
    let is_said = matches!(
        activity.action,
        ProjectAction::Requested { .. } | ProjectAction::Answered { .. }
    );

    h_flex()
        .items_stretch()
        .gap_3()
        .child(
            v_flex()
                .flex_none()
                .items_center()
                .child(
                    h_flex()
                        .size(px(28.0))
                        .flex_none()
                        .justify_center()
                        .rounded_full()
                        .bg(color.opacity(0.14))
                        .child(Icon::new(icon).small().text_color(color)),
                )
                // Leads to the next one.
                .children((!is_last).then(|| div().w(px(1.0)).flex_1().bg(theme.border))),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .pt(px(3.0))
                .pb_5()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_none()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(author),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.muted_foreground)
                                .child(title),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(labels::hour(activity.at)),
                        ),
                )
                .children(detail.map(|detail| {
                    let text = div().text_sm().text_color(theme.muted_foreground).child(
                        SharedString::from(detail.replace(&format!("{folder}/"), "")),
                    );
                    match is_said {
                        true => text
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(theme.muted)
                            .text_color(theme.foreground),
                        false => text,
                    }
                })),
        )
}

fn look(action: &ProjectAction) -> (IconName, Option<Tint>) {
    match action {
        ProjectAction::Requested { .. } => (IconName::MessageSquareText, Some(Tint::Blue)),
        ProjectAction::Answered { .. } => (IconName::MessageSquareReply, Some(Tint::Blue)),
        ProjectAction::Approved { .. } => (IconName::Check, Some(Tint::Green)),
        ProjectAction::Denied { .. } => (IconName::Ban, Some(Tint::Red)),
        ProjectAction::Joined => (IconName::UserPlus, Some(Tint::Purple)),
        ProjectAction::Planned { .. } => (IconName::ListTodo, Some(Tint::Purple)),
        ProjectAction::StepFinished { .. } => (IconName::CircleCheck, Some(Tint::Green)),
        ProjectAction::StepStopped { .. } => (IconName::CircleX, Some(Tint::Red)),
        ProjectAction::Used { skill, .. } => (skill_icon(skill), None),
        ProjectAction::Failed { .. } => (IconName::CircleAlert, Some(Tint::Orange)),
        ProjectAction::Asked { .. } => (IconName::MessageCircleQuestionMark, Some(Tint::Orange)),
        ProjectAction::Said { .. } => (IconName::MessageSquare, None),
        ProjectAction::Noted { .. } => (IconName::StickyNote, None),
        ProjectAction::SentToReview { .. } => (IconName::Search, None),
        ProjectAction::Reviewed { problems } if problems.is_empty() => {
            (IconName::SearchCheck, Some(Tint::Green))
        }
        ProjectAction::Reviewed { .. } => (IconName::SearchAlert, Some(Tint::Orange)),
        ProjectAction::ReviewStopped { .. } => (IconName::SearchX, Some(Tint::Red)),
        ProjectAction::Completed { .. } => (IconName::Flag, Some(Tint::Green)),
    }
}

fn skill_icon(skill: &str) -> IconName {
    match skill {
        "read_file" => IconName::BookOpen,
        "list_files" => IconName::FolderOpen,
        "create_file" => IconName::FilePlus,
        "create_pdf" => IconName::FileText,
        "replace_file" | "replace_own_file" => IconName::FilePen,
        "read_web_page" | "read_trusted_page" => IconName::Globe,
        _ => IconName::Wrench,
    }
}
