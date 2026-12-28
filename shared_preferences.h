#ifndef SHARED_PREFERENCES_H
#define SHARED_PREFERENCES_H

#include <QStringList>

inline constexpr qsizetype kMaxRecentPaths = 10;
void prune_recent_paths(QStringList& paths, bool folders);
void import_shared_preferences();
void export_shared_preferences();

#endif
