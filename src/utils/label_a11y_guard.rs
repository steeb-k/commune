//! A guard against a crash in GTK's accessibility code, for a screen reader
//! and anything else that reads the application over AT-SPI.
//!
//! In GTK before 4.25.1, a label with a link in it can leave a pointer to
//! itself behind in the AT-SPI cache. Once the label is gone -- a room
//! switch drops every row of the timeline -- the next reader to ask the
//! cache for its items makes GTK follow that pointer, and the application
//! aborts on `gtk_at_spi_context_to_ref: assertion 'GTK_IS_AT_SPI_CONTEXT
//! (self)' failed`.
//!
//! How the pointer is left behind, from a debugger on GTK 4.24.1:
//!
//! 1. A reader asks for the label, and GTK realizes the label's context: it
//!    gives it a path, puts it in the cache under that path, and describes it
//!    to the reader. Only after all that does it mark it realized.
//! 2. Describing it counts its children. The children of a label are its links,
//!    which `GtkLabel` makes the first time they are asked for.
//! 3. A new link is realized at once, and described, and describing a link
//!    names its parent -- for which GTK realizes the label's context. That
//!    context is not marked realized yet, so it is realized a second time: a
//!    second path, a second entry in the cache.
//! 4. When the label goes, its context is taken out of the cache under the path
//!    it has now. The entry under the first path stays, pointing at freed
//!    memory.
//!
//! GTK 4.25.1 makes the cache hold weak references and drop entries whose
//! path is not the context's (`5c7a8705`, "a11y: protect cached contexts
//! during `GetItems`"). 4.24.2 does not have it.
//!
//! The guard breaks the loop at step 2: while a label's context is not
//! realized, the label says it has no children, so no link is made in the
//! middle of the label's own realization. Asked again afterwards it answers
//! as GTK wrote it, and the links are made against a context that is
//! realized. Nothing outside a reader's questions goes through this, so
//! without a reader it costs nothing.
//!
//! It is done by replacing one entry in the table of `GtkLabel`'s
//! `GtkAccessible` implementation, because `GtkLabel` cannot be subclassed
//! and the labels that carry links are everywhere: the messages, the room
//! topics, libadwaita's own dialogs.

use std::{ptr, sync::OnceLock};

use gtk::{ffi, glib, glib::translate::*, prelude::*};

/// The signature of `GtkAccessibleInterface.get_first_accessible_child`.
type FirstAccessibleChildFn =
    unsafe extern "C" fn(*mut ffi::GtkAccessible) -> *mut ffi::GtkAccessible;

/// `GtkLabel`'s own answer to which accessible child is its first.
static LABEL_FIRST_ACCESSIBLE_CHILD: OnceLock<FirstAccessibleChildFn> = OnceLock::new();

/// Install the guard, on the versions of GTK that need it.
///
/// GTK must have been initialized, and this must be called from the main
/// thread.
pub(crate) fn install() {
    let version = (
        gtk::major_version(),
        gtk::minor_version(),
        gtk::micro_version(),
    );
    if version >= (4, 25, 1) {
        return;
    }

    // SAFETY: the class reference is kept for the life of the process, so
    // the interface table it owns stays where it is; the table is only ever
    // read by GTK on the main thread, which is where it is written here;
    // and the replacement has the signature of the entry it replaces.
    unsafe {
        let class = glib::gobject_ffi::g_type_class_ref(gtk::Label::static_type().into_glib());
        let iface = glib::gobject_ffi::g_type_interface_peek(
            class,
            gtk::Accessible::static_type().into_glib(),
        )
        .cast::<ffi::GtkAccessibleInterface>();

        if iface.is_null() {
            return;
        }
        let Some(original) = (*iface).get_first_accessible_child else {
            return;
        };

        if LABEL_FIRST_ACCESSIBLE_CHILD.set(original).is_ok() {
            (*iface).get_first_accessible_child = Some(label_first_accessible_child);
        }
    }
}

/// The first accessible child of a label: none while the label's context is
/// not realized, and what `GtkLabel` says otherwise.
unsafe extern "C" fn label_first_accessible_child(
    accessible: *mut ffi::GtkAccessible,
) -> *mut ffi::GtkAccessible {
    // SAFETY: GTK calls this with a valid `GtkLabel`.
    unsafe {
        if !context_is_realized(accessible) {
            return ptr::null_mut();
        }

        match LABEL_FIRST_ACCESSIBLE_CHILD.get() {
            Some(original) => original(accessible),
            None => ptr::null_mut(),
        }
    }
}

/// Whether the accessibility context of the given object is realized.
///
/// An object with no context -- a widget on its way out -- is not. A GTK
/// whose contexts do not say is taken to have realized it, which leaves
/// that GTK as it was.
///
/// # Safety
///
/// `accessible` must point to a valid `GtkAccessible`.
unsafe fn context_is_realized(accessible: *mut ffi::GtkAccessible) -> bool {
    // The binding's `at_context()` takes the answer to be there, and it is
    // not for a widget that is being destroyed.
    // SAFETY: the caller's; the function returns a new reference or null.
    let context: Option<gtk::ATContext> =
        unsafe { from_glib_full(ffi::gtk_accessible_get_at_context(accessible)) };
    let Some(context) = context else {
        return false;
    };

    if context.find_property("realized").is_none() {
        return true;
    }

    context.property::<bool>("realized")
}
