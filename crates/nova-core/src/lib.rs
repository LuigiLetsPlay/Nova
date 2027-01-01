//! Novas Kern. Alles hier ist unabhängig von der Oberfläche und wird getestet.

pub mod abo;
pub mod angesprochen;
pub mod brain;
pub mod brille;
pub mod brille_discord;
pub mod calendar;
pub mod cockpit;
pub mod computer;
pub mod dateien;
pub mod db;
pub mod freellm;
pub mod freistimme;
pub mod hand;
pub mod handy;
pub mod handyfern;
pub mod hearing;
pub mod link;
pub mod memory;
pub mod nutzung;
pub mod programme;
pub mod relay;
pub mod scheduler;
pub mod schutz;
pub mod settings;
pub mod tonfall;
pub mod tools;
pub mod voice;
pub mod welt;
pub mod voiceprint;
pub mod wache;
pub mod wakeword;
pub mod wege;

pub use brain::Brain;
pub use settings::Settings;
