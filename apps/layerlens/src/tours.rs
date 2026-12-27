//! The texts of the tutorials; [`crate::tour`] shows them.

use crate::tour::{Spot, Step, Tour};

/// A card at one element.
const fn at(spot: Spot, title: &'static str, text: &'static str) -> Step {
    Step { spot: Some(spot), title, text }
}

/// A plain card in the middle of the window.
const fn card(title: &'static str, text: &'static str) -> Step {
    Step { spot: None, title, text }
}

pub static WELCOME: Tour = Tour {
    id: "welcome",
    steps: &[
        at(Spot::Open, "Open your print", "Pick the file your slicer made. You can also drop it onto the window."),
        at(Spot::Samples, "No file at hand?", "Try one of the sample prints. Nothing you do here can break anything."),
        at(Spot::Steps, "Four steps", "Work from left to right: look, check, improve, take a photo. You can jump anywhere."),
        at(Spot::Settings, "Settings", "Make the text bigger or show more options here. You can bring these tips back too."),
    ],
};

pub static PREVIEW: Tour = Tour {
    id: "preview",
    steps: &[
        at(Spot::Picture, "Your print", "Drag to turn it around. Scroll to zoom in and out."),
        at(Spot::Filaments, "Colours", "These are the plastics your file uses. Change one to see how it would look."),
        at(Spot::Layers, "Layer by layer", "Look inside, one layer at a time. Move up and down to watch the print grow."),
        at(Spot::AsPrinted, "As printed", "Switch this on to see the lines the way a printer really lays them. It takes a moment."),
        at(Spot::Next, "Next step", "When you like what you see, go on from here. LayerLens then looks for problems."),
    ],
};

pub static CHECK: Tour = Tour {
    id: "check",
    steps: &[at(
        Spot::CheckButton,
        "Find problems first",
        "Press this to print it in the computer. You see what goes wrong before you use any plastic.",
    )],
};

pub static FLAWS: Tour = Tour {
    id: "flaws",
    steps: &[
        at(Spot::Verdict, "The answer", "This says in short whether your print will work. It is a good guess, not a promise."),
        at(Spot::Flaws, "Each problem", "Click one to see it up close. The worst ones are red."),
        at(Spot::Picture, "Rings in the picture", "Every ring marks a problem. Click a ring to go there."),
    ],
};

pub static IMPROVE: Tour = Tour {
    id: "improve",
    steps: &[
        at(Spot::Goals, "What matters to you?", "Move the sliders towards what you care about. Smooth, strong, fast or little support."),
        at(Spot::Optimize, "Let it try", "LayerLens tries other settings and keeps the best. You can stop at any time."),
        card("Your file is safe", "Your own file is never changed. You save the result as a new one."),
    ],
};

pub static PHOTO: Tour = Tour {
    id: "photo",
    steps: &[
        at(Spot::Scenes, "Pick a place", "A studio, an open book, the print bed or a workbench. Just click to try."),
        at(Spot::Light, "Light", "Turn the lamp around your print. Side light shows the fine lines best."),
        at(Spot::Lens, "Camera", "Zoom like with a real camera and blur the background. Small changes go a long way."),
        at(Spot::SaveImage, "Save the picture", "This makes a clean image file to share. A large one takes a little longer."),
    ],
};

pub static PRINTER: Tour = Tour {
    id: "printer",
    steps: &[
        at(
            Spot::Calibrate,
            "Teach it your printer",
            "Print one small test part and compare it with the pictures. The check then fits your printer better.",
        ),
        at(Spot::Printer, "Printer settings", "These numbers describe your printer and your room. Leave them as they are if unsure."),
        card("Free to try", "Nothing here changes your real printer. You can always go back."),
    ],
};

/// Every tutorial.
pub fn all() -> [&'static Tour; 7] {
    [&WELCOME, &PREVIEW, &CHECK, &FLAWS, &IMPROVE, &PHOTO, &PRINTER]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tour_is_short_and_has_a_known_name() {
        let ids = all().map(|t| t.id);
        assert_eq!(ids, ["welcome", "preview", "check", "flaws", "improve", "photo", "printer"]);
        for tour in all() {
            let fewest = if tour.id == "check" { 1 } else { 3 };
            assert!((fewest..=5).contains(&tour.steps.len()), "{} has {} steps", tour.id, tour.steps.len());
            for step in tour.steps {
                assert!(!step.title.is_empty() && step.text.matches(['.', '?']).count() >= 2, "{}: {}", tour.id, step.text);
            }
        }
    }
}
