pub mod engine;
pub mod history_stack;
pub mod hit_test;
pub mod render_effects;
pub mod render_shapes;
pub mod render_text;

pub use engine::{
    AnnotationDocument, clear_render_caches, composite_annotations, render_annotation_layer,
};
pub use hit_test::{hit_test_items, hit_test_items_scaled, item_bounding_rect, snap_angle_45};
