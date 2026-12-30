#include "rt.hpp"
#include "rt/src/bridge.rs.h"
#include <QAbstractListModel>
#include <QClipboard>
#include <QDirIterator>
#include <QFile>
#include <QFileInfo>
#include <QFileSystemWatcher>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QIcon>
#include <QKeySequence>
#include <QMutex>
#include <QJSEngine>
#include <QJSValue>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QPointer>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQmlExpression>
#include <QQmlPropertyMap>
#include <QQuickItem>
#include <QQuickWindow>
#include <QScopeGuard>
#include <QSurfaceFormat>
#include <QTemporaryDir>
#include <QTimer>
#include <algorithm>
#include <memory>
#include <optional>
#include <utility>

// What QTest itself uses to press keys and buttons.
Q_GUI_EXPORT void qt_handleKeyEvent(QWindow *, QEvent::Type, int, Qt::KeyboardModifiers, const QString & = QString(), bool = false, ushort = 1);
Q_GUI_EXPORT void qt_handleMouseEvent(QWindow *, const QPointF &, const QPointF &, Qt::MouseButtons, Qt::MouseButton, QEvent::Type, Qt::KeyboardModifiers, int);
Q_GUI_EXPORT void qt_handleWheelEvent(QWindow *, const QPointF &, const QPointF &, QPoint, QPoint, Qt::KeyboardModifiers, Qt::ScrollPhase);

namespace {
QString text(rust::Str s) {
  return QString::fromUtf8(s.data(), qsizetype(s.size()));
}
QQmlPropertyMap *map(QObject *of) {
#if QT_VERSION >= QT_VERSION_CHECK(6, 11, 0)
  return QQmlPropertyMap::create(of);
#else
  return new QQmlPropertyMap(of);
#endif
}
// Qt 6.8 needs a document. Only scalars need wrapping.
QVariant decode(const QByteArray &json) {
  if (json.startsWith('[') || json.startsWith('{'))
    return QJsonDocument::fromJson(json).toVariant();
  return QJsonDocument::fromJson('[' + json + ']').array().at(0).toVariant();
}
QByteArray encode(const QVariant &value) {
  auto v = value;
  if (v.canConvert<QJSValue>())
    v = v.value<QJSValue>().toVariant();
  const auto all = QJsonDocument(QJsonArray{QJsonValue::fromVariant(v)}).toJson(QJsonDocument::Compact);
  return all.mid(1, all.size() - 2);
}
rust::Str lend(const QByteArray &b) {
  return rust::Str(b.constData(), size_t(b.size()));
}
}

// A list of objects. Keep the key alongside each row so that moving one does
// not repeatedly convert its fields between Qt types.
class List : public QAbstractListModel {
  Q_OBJECT
  Q_PROPERTY(int count READ count NOTIFY countChanged)
  struct Row {
    QString id;
    QJsonObject fields;
  };
  QList<Row> rows;
  QString key; // empty if the current snapshot cannot be matched by key
  QHash<QString, int> positions; // only built when a caller uses edit_list
  QStringList names;
  QHash<QString, int> roleByName;
  static constexpr int firstRole = Qt::UserRole + 1;

  // A sort can displace every row. Use a single layout change for that case.
  // A view may register more persistent indexes in layoutAboutToBeChanged.
  void sortRows(const QHash<QString, int> &destination) {
    QList<Row> sorted(count());
    for (const auto &row : std::as_const(rows))
      sorted[destination.value(row.id)] = row;
    emit layoutAboutToBeChanged();
    const auto before = persistentIndexList();
    QModelIndexList after;
    after.reserve(before.size());
    for (const auto &at : before)
      after.append(index(destination.value(rows.at(at.row()).id)));
    rows.swap(sorted);
    changePersistentIndexList(before, after);
    emit layoutChanged();
  }

  // Keep the missing keys until the layout change has remapped persistent
  // indexes. Qt can then invalidate them together in a single removal.
  void sortAndTrim(QHash<QString, int> &destination) {
    const int kept = int(destination.size());
    if (count() > kept)
      for (const auto &row : std::as_const(rows))
        if (!destination.contains(row.id))
          destination.insert(row.id, int(destination.size()));
    sortRows(destination);
    if (count() > kept) {
      beginRemoveRows({}, kept, count() - 1);
      rows.resize(kept);
      endRemoveRows();
    }
  }

  void reconcile(const QList<Row> &next, QHash<QString, int> &destination) {
    QList<bool> present(next.size(), false);
    int breaks = 0, expected = 0, additions = int(next.size());
    for (const auto &row : std::as_const(rows)) {
      const int to = destination.value(row.id, -1);
      if (to >= 0) {
        present[to] = true;
        --additions;
        if (to != expected)
          ++breaks;
        expected = to + 1;
      } else {
        expected = -1;
      }
    }
    // Keep small lists and localized edits on moves so delegates can follow
    // their keys. Bound repeated scans and shifts for fragmented large edits.
    if (breaks > 32 && (count() > 128 || next.size() > 128)) {
      // Append new rows, sort once (without changing size), then trim the tail.
      if (additions) {
        beginInsertRows({}, count(), count() + additions - 1);
        for (int i = 0; i < next.size(); ++i)
          if (!present.at(i))
            rows.append(next.at(i));
        endInsertRows();
      }
      sortAndTrim(destination);
      return;
    }

    // Notify once per contiguous range, including when the list becomes empty.
    for (int end = count(); end > 0;) {
      if (destination.contains(rows.at(end - 1).id)) {
        --end;
        continue;
      }
      int start = end - 1;
      while (start && !destination.contains(rows.at(start - 1).id))
        --start;
      beginRemoveRows({}, start, end - 1);
      rows.remove(start, end - start);
      endRemoveRows();
      end = start;
    }
    for (int i = 0; i < next.size();) {
      if (present.at(i)) {
        ++i;
        continue;
      }
      const int start = i;
      while (i < next.size() && !present.at(i))
        ++i;
      beginInsertRows({}, start, i - 1);
      rows.insert(start, i - start, Row{});
      std::copy(next.cbegin() + start, next.cbegin() + i, rows.begin() + start);
      endInsertRows();
    }

    // The sets of keys now match. Move whole runs for changes such as a drag.
    for (int i = 0; i < count(); ++i) {
      if (rows.at(i).id == next.at(i).id)
        continue;
      int at = i + 1;
      while (rows.at(at).id != next.at(i).id)
        ++at;
      int end = at + 1;
      while (end < count() && rows.at(end).id == next.at(i + (end - at)).id)
        ++end;
      beginMoveRows({}, at, end - 1, {}, i);
      std::rotate(rows.begin() + i, rows.begin() + at, rows.begin() + end);
      endMoveRows();
      i += end - at - 1;
    }
  }

  void update(int i, const QJsonObject &fields) {
    // QVariant equality can equate true and 1, even inside a nested object.
    // Keep JSON types until a view actually asks for the role.
    const auto &old = rows.at(i).fields;
    if (old == fields)
      return;
    QList<int> changed;
    for (auto it = fields.constBegin(); it != fields.constEnd(); ++it)
      if (old.value(it.key()) != it.value())
        changed.append(roleByName.value(it.key()));
    for (auto it = old.constBegin(); it != old.constEnd(); ++it)
      if (!fields.contains(it.key()))
        changed.append(roleByName.value(it.key()));
    rows[i].fields = fields;
    emit dataChanged(index(i), index(i), changed);
  }

  void indexRows(int first, int end) {
    for (int i = first; i < end; ++i)
      positions.insert(rows.at(i).id, i);
  }

  void erase(QList<int> gone, bool resetting) {
    if (gone.isEmpty())
      return;
    std::sort(gone.begin(), gone.end());
    int runs = 1;
    for (int i = 1; i < gone.size(); ++i)
      if (gone.at(i) != gone.at(i - 1) + 1)
        ++runs;
    if (resetting) {
      rows.removeIf([this](const Row &row) { return !positions.contains(row.id); });
    } else if (runs > 32 && count() > 128) {
      // Bound shifts for a large, fragmented deletion, as in reconcile().
      QHash<QString, int> destination;
      destination.reserve(count());
      for (const auto &row : std::as_const(rows))
        if (positions.contains(row.id))
          destination.insert(row.id, int(destination.size()));
      sortAndTrim(destination);
    } else {
      // Work backwards so the remaining row numbers stay valid.
      for (int i = int(gone.size()); i > 0;) {
        const int last = gone.at(--i);
        while (i && gone.at(i - 1) + 1 == gone.at(i))
          --i;
        const int first = gone.at(i);
        beginRemoveRows({}, first, last);
        rows.remove(first, last - first + 1);
        endRemoveRows();
      }
    }
    indexRows(gone.first(), count());
  }

  void move(int from, int before, bool resetting) {
    if (before < 0 || before == from || before == from + 1)
      return;
    if (!resetting && !beginMoveRows({}, from, from, {}, before))
      return;
    const int to = before > from ? before - 1 : before;
    rows.move(from, to);
    indexRows(std::min(from, to), std::max(from, to) + 1);
    if (!resetting)
      endMoveRows();
  }

public:
  using QAbstractListModel::QAbstractListModel;
  int count() const { return int(rows.size()); }
  int rowCount(const QModelIndex &parent = {}) const override {
    return parent.isValid() ? 0 : count();
  }
  QHash<int, QByteArray> roleNames() const override {
    QHash<int, QByteArray> roles;
    for (int i = 0; i < names.size(); ++i)
      roles.insert(firstRole + i, names.at(i).toUtf8());
    return roles;
  }
  QVariant data(const QModelIndex &at, int role) const override {
    if (!at.isValid() || at.row() >= count() || role < firstRole || role - firstRole >= names.size())
      return {};
    return rows.at(at.row()).fields.value(names.at(role - firstRole)).toVariant();
  }
  Q_INVOKABLE QVariantMap get(int row) const { return rows.value(row).fields.toVariantMap(); }

  void set(const QString &by, const QJsonArray &values) {
    const int before = count();
    QList<Row> next;
    next.reserve(values.size());
    QStringList added;
    auto known = roleByName;
    bool sameOrder = !key.isEmpty() && by == key && before == values.size();
    for (const auto &v : values) {
      const auto fields = v.toObject();
      for (auto it = fields.constBegin(); it != fields.constEnd(); ++it)
        if (!known.contains(it.key())) {
          known.insert(it.key(), firstRole + int(known.size()));
          added.append(it.key());
        }
      const auto id = fields.value(by).toVariant().toString();
      sameOrder = sameOrder && id == rows.at(next.size()).id;
      next.append(Row{id, fields});
    }

    // An edit in place needs no index. Otherwise validate both snapshots:
    // a previous duplicate key must not survive a return to unique keys.
    QHash<QString, int> destination;
    bool keyed = !by.isEmpty();
    if (!sameOrder && keyed) {
      destination.reserve(next.size());
      for (int i = 0; i < next.size(); ++i)
        destination.insert(next.at(i).id, i);
      keyed = destination.size() == next.size() && !destination.contains(QString());
    }
    if (!sameOrder)
      positions.clear();
    if (!added.isEmpty() || !keyed || by != key) {
      beginResetModel();
      names.append(added);
      roleByName.swap(known);
      rows.swap(next);
      key = keyed ? by : QString();
      endResetModel();
    } else {
      if (!sameOrder)
        reconcile(next, destination);
      for (int i = 0; i < count(); ++i)
        update(i, next.at(i).fields);
    }
    if (count() != before)
      emit countChanged();
  }

  void edit(const QJsonArray &changes) {
    const int before = count();
    if (positions.isEmpty()) {
      positions.reserve(before);
      indexRows(0, before);
    }

    // Qt needs a reset to discover new roles. At most one per group, and
    // only for a row that will actually be inserted or changed.
    bool resetting = false;
    const auto roles = [&](const QJsonObject &fields) {
      for (auto it = fields.constBegin(); it != fields.constEnd(); ++it) {
        if (roleByName.contains(it.key()))
          continue;
        if (!resetting) {
          beginResetModel();
          resetting = true;
        }
        roleByName.insert(it.key(), firstRole + int(names.size()));
        names.append(it.key());
      }
    };
    QList<Row> pending;
    const auto append = [&] {
      if (pending.isEmpty())
        return;
      if (!resetting)
        beginInsertRows({}, count(), count() + int(pending.size()) - 1);
      rows.append(std::move(pending));
      pending.clear();
      if (!resetting)
        endInsertRows();
    };

    for (qsizetype i = 0; i < changes.size();) {
      const auto op = changes.at(i++).toArray();
      const auto kind = op.at(0).toString();
      const bool upsert = kind == "upsert";
      const auto id = (upsert ? op.at(1).toObject().value(key) : op.at(1)).toVariant().toString();
      if (id.isEmpty()) {
        qWarning() << "Rt: list edit missing a nonempty key" << key;
        continue;
      }
      const int at = positions.value(id, -1);
      if (upsert && at < 0) {
        const auto fields = op.at(1).toObject();
        roles(fields);
        positions.insert(id, count() + int(pending.size()));
        pending.append(Row{id, fields});
        continue;
      }
      append();
      if (kind == "remove") {
        QList<int> gone;
        if (at >= 0) {
          gone.append(at);
          positions.remove(id);
        }
        while (i < changes.size()) {
          const auto next = changes.at(i).toArray();
          if (next.at(0).toString() != "remove")
            break;
          ++i;
          auto it = positions.find(next.at(1).toVariant().toString());
          if (it != positions.end()) {
            gone.append(it.value());
            positions.erase(it);
          }
        }
        erase(std::move(gone), resetting);
      } else if (at >= 0) {
        if (kind == "before" || kind == "end") {
          move(at, kind == "end" ? count() : positions.value(op.at(2).toVariant().toString(), -1), resetting);
          continue;
        }
        auto fields = upsert ? op.at(1).toObject() : rows.at(at).fields;
        if (!upsert) {
          const auto patch = op.at(2).toObject();
          for (auto it = patch.constBegin(); it != patch.constEnd(); ++it)
            if (it.key() != key)
              fields.insert(it.key(), it.value());
        }
        roles(fields);
        if (resetting)
          rows[at].fields = fields;
        else
          update(at, fields);
      }
    }
    append();
    if (resetting)
      endResetModel();
    if (count() != before)
      emit countChanged();
  }
  bool keyed() const { return !key.isEmpty(); }
signals:
  void countChanged();
};

// Files somebody else may write. Most programs replace a file rather than write
// into it, so its folder is watched as well.
class Follow : public QObject {
  Q_OBJECT
  QFileSystemWatcher watch;
  QTimer settle;
  QHash<QString, QString> was;

  static QString stamp(const QString &path) {
    const QFileInfo f(path);
    return f.exists() ? QString("%1 %2").arg(f.lastModified().toMSecsSinceEpoch()).arg(f.isDir() ? 0 : f.size()) : QString();
  }
  void arm() {
    QSet<QString> all;
    for (auto it = was.cbegin(); it != was.cend(); ++it) {
      QFileInfo at(it.key());
      if (at.exists())
        all.insert(it.key());
      // The nearest folder there is: the others may be made later.
      do
        at = QFileInfo(at.absolutePath());
      while (!at.exists() && !at.isRoot());
      all.insert(at.absoluteFilePath());
    }
    const auto files = watch.files() + watch.directories();
    const QSet<QString> now(files.cbegin(), files.cend());
    if (const auto gone = now - all; !gone.isEmpty())
      watch.removePaths(gone.values());
    if (const auto fresh = all - now; !fresh.isEmpty())
      watch.addPaths(fresh.values());
  }

public:
  Follow() {
    settle.setSingleShot(true);
    settle.setInterval(60);
    connect(&watch, &QFileSystemWatcher::fileChanged, &settle, qOverload<>(&QTimer::start));
    connect(&watch, &QFileSystemWatcher::directoryChanged, &settle, qOverload<>(&QTimer::start));
    connect(&settle, &QTimer::timeout, this, [this] {
      arm();
      for (auto it = was.begin(); it != was.end(); ++it)
        if (const auto now = stamp(it.key()); now != it.value()) {
          it.value() = now;
          const auto path = it.key().toUtf8();
          rt::changed(lend(path));
        }
    });
  }
  void set(const QStringList &paths) {
    QHash<QString, QString> next;
    for (const auto &p : paths)
      next.insert(p, was.contains(p) ? was.value(p) : stamp(p));
    was = next;
    arm();
    settle.start(); // for what happened before it was watched
  }
};

// `hand` in RT_SCRIPT: what a person would do. An item, or its objectName.
class Hand : public QObject {
  Q_OBJECT
  QQuickWindow *const window;
  int clock = 1000;

  QPointF place(const QVariant &what, const QVariant &x, const QVariant &y) {
    const auto item = what.value<QObject *>() ? qobject_cast<QQuickItem *>(what.value<QObject *>()) : find(what.toString());
    if (!item) {
      qCritical() << "RT_SCRIPT: nothing here is called" << what.toString();
      return {};
    }
    const auto at = item->mapToScene({x.isValid() ? x.toReal() : item->width() / 2, y.isValid() ? y.toReal() : item->height() / 2});
    if (!QRectF({}, window->size()).contains(at))
      qCritical() << "RT_SCRIPT: out of sight:" << (item->objectName().isEmpty() ? item->metaObject()->className() : item->objectName());
    return at;
  }
  void mouse(QPointF at, QEvent::Type type, Qt::MouseButton button, Qt::MouseButtons held) {
    qt_handleMouseEvent(window, at, window->mapToGlobal(at), held, button, type, Qt::NoModifier, clock += 10);
  }
  static QQuickItem *search(QQuickItem *in, const QString &name) {
    if (!in->isVisible())
      return nullptr;
    if (in->objectName() == name)
      return in;
    for (auto child : in->childItems())
      if (auto hit = search(child, name))
        return hit;
    return nullptr;
  }

public:
  explicit Hand(QQuickWindow *w) : QObject(w), window(w) {}
  Q_INVOKABLE QQuickItem *find(const QString &name) { return search(window->contentItem(), name); }
  Q_INVOKABLE void over(const QVariant &what, const QVariant &x = {}, const QVariant &y = {}) {
    mouse(place(what, x, y), QEvent::MouseMove, Qt::NoButton, Qt::NoButton);
  }
  Q_INVOKABLE void tap(const QVariant &what, const QVariant &x = {}, const QVariant &y = {}, const QString &button = "left") {
    const auto at = place(what, x, y);
    const auto b = button == "right" ? Qt::RightButton : button == "middle" ? Qt::MiddleButton : Qt::LeftButton;
    clock += 1000; // or two of them are a double click
    mouse(at, QEvent::MouseMove, Qt::NoButton, Qt::NoButton);
    mouse(at, QEvent::MouseButtonPress, b, b);
    mouse(at, QEvent::MouseButtonRelease, b, Qt::NoButton);
  }
  // From the middle of it, by so many pixels.
  Q_INVOKABLE void drag(const QVariant &what, qreal dx, qreal dy) {
    const auto at = place(what, {}, {});
    clock += 1000;
    mouse(at, QEvent::MouseMove, Qt::NoButton, Qt::NoButton);
    mouse(at, QEvent::MouseButtonPress, Qt::LeftButton, Qt::LeftButton);
    for (int i = 1; i <= 10; ++i)
      mouse(at + QPointF(dx, dy) * i / 10, QEvent::MouseMove, Qt::NoButton, Qt::LeftButton);
    mouse(at + QPointF(dx, dy), QEvent::MouseButtonRelease, Qt::LeftButton, Qt::NoButton);
  }
  Q_INVOKABLE void wheel(const QVariant &what, int notches) {
    const auto at = place(what, {}, {});
    qt_handleWheelEvent(window, at, window->mapToGlobal(at), {}, {0, notches * 120}, Qt::NoModifier, Qt::NoScrollPhase);
  }
  // "Ctrl+Z", "Return" or "Down".
  Q_INVOKABLE void key(const QString &name) {
    const auto keys = QKeySequence::fromString(name);
    if (keys.isEmpty()) {
      qCritical() << "RT_SCRIPT: no such key" << name;
      return;
    }
    const auto k = keys[0].key();
    const auto mods = keys[0].keyboardModifiers();
    const auto words = !(mods & ~Qt::ShiftModifier) && k < 0x100 ? QString(QChar(char16_t(k))).toLower() : QString();
    qt_handleKeyEvent(window, QEvent::KeyPress, k, mods, words);
    qt_handleKeyEvent(window, QEvent::KeyRelease, k, mods, words);
  }
  Q_INVOKABLE void type(const QString &words) {
    for (const auto c : words) {
      const int k = c.toUpper().unicode();
      qt_handleKeyEvent(window, QEvent::KeyPress, k, Qt::NoModifier, QString(c));
      qt_handleKeyEvent(window, QEvent::KeyRelease, k, Qt::NoModifier, QString(c));
    }
  }
  Q_INVOKABLE bool shot(const QString &file) {
    const bool good = window->grabWindow().save(file, "PNG");
    if (!good)
      qCritical() << "Could not save" << file;
    return good;
  }
};

// Shared with post(). Only plain data crosses between threads.
static QMutex gate;
static QHash<QString, QByteArray> snapshots;

// `Rt` in QML.
class Rt : public QObject {
  Q_OBJECT
  Q_PROPERTY(QQmlPropertyMap *state READ state CONSTANT)
  Q_PROPERTY(QQmlPropertyMap *lists READ lists CONSTANT)
  QQmlPropertyMap &values = *map(this), &models = *map(this);
  using Key = QPair<QString, QString>; // command name and caller's key
  struct Pending {
    QJSValue held;
    std::optional<Key> key;
  };
  QHash<quint64, Pending> waiting;
  QHash<Key, quint64> newest;
  QJSValue makePromise;
  QHash<QString, quint64> edited;
  quint64 last = 0;
  Follow follow;

public:
  QQmlApplicationEngine *engine = nullptr;
  Rt() {
    connect(&values, &QQmlPropertyMap::valueChanged, this,
            [this](const QString &name, const QVariant &value) {
              const QString field = name;
              const auto before = edited.value(field);
              const auto n = field.toUtf8(), v = encode(value);
              // JS getters can write the field again while it is encoded.
              if (edited.value(field) != before)
                return;
              if (!engine->hasError()) {
                if (auto revision = rt::written(lend(n), lend(v))) {
                  edited.insert(field, revision);
                  return;
                }
                engine->throwError(QJSValue::TypeError, "Invalid JSON for Rt.state." + field);
              }
              // The map has already accepted this edit. Restore the last
              // committed value without notifying a Rust watcher.
              const auto error = engine->catchError();
              const auto old = rt::current(lend(n));
              if (old.empty())
                values.clear(field);
              else
                values.insert(field, decode(QByteArray(old.data(), qsizetype(old.size()))));
              engine->throwError(error);
            });
  }
  QQmlPropertyMap *state() { return &values; }
  QQmlPropertyMap *lists() { return &models; }

private:
  QJSValue finish(quint64 id) {
    auto pending = waiting.take(id);
    if (pending.key)
      newest.remove(*pending.key);
    return pending.held;
  }
  void reject(QJSValue held, const QString &reason) {
    held.property("no").call({engine->newErrorObject(QJSValue::GenericError, reason)});
  }
  void cancelled(quint64 id) {
    {
      // Release large pending snapshots even during a burst of replacements
      // in a single QML event. Delivery also checks the pending promise.
      const QMutexLocker lock(&gate);
      snapshots.remove(QString::number(id));
    }
    reject(finish(id), "cancelled");
  }
  QJSValue request(const QString &name, const QVariant &args, std::optional<Key> key) {
    if (!makePromise.isCallable())
      makePromise = engine->evaluate("(() => { const p = {}; p.promise = new Promise((yes, no) => { p.yes = yes; p.no = no }); return p })");
    auto held = makePromise.call();
    const auto n = name.toUtf8();
    if (key) {
      if (!rt::is_background(lend(n))) {
        reject(held, "latest requires a background command");
        return held.property("promise");
      }
      // The worker may already have posted a reply. Withdraw the promise
      // even then, so its queued result can never replace fresher data.
      if (const auto old = newest.value(*key)) {
        rt::cancel(old);
        cancelled(old);
      }
    }
    // Bound unacknowledged calls without blocking the event loop.
    if (waiting.size() >= 4096) {
      reject(held, "too many pending calls");
      return held.property("promise");
    }
    // Encoding can itself call Rt.call through a getter.
    const auto id = ++last;
    waiting.insert(id, {held, key});
    if (key)
      newest.insert(*key, id);
    const auto a = encode(args);
    if (engine->hasError()) {
      // A throwing JS getter leaves a partial QVariant behind. Propagate
      // the exception through this promise without dispatching that value.
      const auto error = engine->catchError();
      if (waiting.contains(id))
        finish(id).property("no").call({error});
    } else if (waiting.contains(id) && !rt::called(id, lend(n), lend(a))) {
      reject(finish(id), "command queue full");
    }
    return held.property("promise");
  }

public:
  Q_INVOKABLE QJSValue call(const QString &name, const QVariant &args = {}) {
    return request(name, args, std::nullopt);
  }
  Q_INVOKABLE QJSValue latest(const QString &name, const QVariant &args = {}, const QString &key = {}) {
    return request(name, args, Key{name, key});
  }
  Q_INVOKABLE bool cancel(const QJSValue &promise) {
    for (auto it = waiting.cbegin(); it != waiting.cend(); ++it) {
      if (!it.value().held.property("promise").strictlyEquals(promise))
        continue;
      if (!rt::cancel(it.key()))
        return false;
      cancelled(it.key());
      return true;
    }
    return false;
  }
  Q_INVOKABLE void copy(const QString &words) {
    QGuiApplication::clipboard()->setText(words);
  }

  void take(const QString &what, const QString &name, const QByteArray &json, quint64 edits = 0) {
    if (what == "yes" || what == "no") {
      auto held = finish(name.toULongLong());
      if (held.isObject()) {
        if (what == "yes")
          held.property("yes").call({engine->toScriptValue(decode(json))});
        else
          reject(held, decode(json).toString());
      }
      return;
    }
    if (what == "progress") {
      const auto held = waiting.value(name.toULongLong()).held;
      if (held.isObject())
        emit progress(held.property("promise"), decode(json));
      return;
    }
    if (what == "list" || what == "edit") {
      const auto parts = QJsonDocument::fromJson(json).array();
      auto model = models.value(name).value<List *>();
      if (what == "edit") {
        if (model && model->keyed())
          model->edit(parts);
        else
          qWarning() << "Rt: edit_list requires a list with unique keys:" << name;
        return;
      }
      if (!model) {
        model = new List(this);
        models.insert(name, QVariant::fromValue(model));
      }
      model->set(parts.at(0).toString(), parts.at(1).toArray());
      return;
    }
    // A QML write is synchronous. Ignore only messages that predate such a
    // write on this field, including edits made by bindings during a batch.
    const auto set = [this, edits](const QString &field, const QVariant &v) {
      if (edited.value(field) <= edits)
        values.insert(field, v);
    };
    const auto value = decode(json);
    if (what == "state") {
      set(name, value);
    } else if (what == "batch") {
      const auto pairs = value.toList();
      for (const auto &pair : pairs) {
        const auto items = pair.toList();
        set(items.at(0).toString(), items.at(1));
      }
    } else if (what == "event") {
      emit said(name, value);
    } else if (what == "follow") {
      follow.set(value.toStringList());
    } else if (what == "raise") {
      if (const auto w = qobject_cast<QQuickWindow *>(engine->rootObjects().value(engine->rootObjects().size() - 1))) {
        // Qt takes it from there when it asks for the focus.
        if (const auto token = value.toString().toUtf8(); !token.isEmpty())
          qputenv("XDG_ACTIVATION_TOKEN", token);
        if (w->visibility() == QWindow::Minimized)
          w->showNormal();
        w->show();
        w->raise();
        w->requestActivate();
      }
    } else if (what == "quit") {
      QCoreApplication::exit(value.toInt());
    }
  }
signals:
  void said(const QString &name, const QVariant &data);
  void progress(const QJSValue &request, const QVariant &data);
};
#include "rt.moc"

static QPointer<Rt> live;
// While the application goes, a thread may still have something to say.
static bool open = false;

namespace rt {
// From any thread. The application outlives the event; the receiver is looked
// for only on its own thread. Posted in order, taken in order.
void post(rust::Str what, rust::Str name, rust::Str value, std::uint64_t edits) {
  auto w = text(what), n = text(name);
  QByteArray v(value.data(), qsizetype(value.size()));
  const QMutexLocker held(&gate);
  if (!open)
    return;
  if (w == "progress") {
    // One queued delivery per task, even if the worker reports thousands
    // of times in one frame. Never hold the gate while running QML.
    const bool queued = snapshots.contains(n);
    snapshots.insert(n, v);
    if (!queued)
      QMetaObject::invokeMethod(QCoreApplication::instance(), [n] {
        QByteArray snapshot;
        {
          const QMutexLocker lock(&gate);
          snapshot = snapshots.take(n);
        }
        if (live) live->take("progress", n, snapshot);
      }, Qt::QueuedConnection);
    return;
  }
  QMetaObject::invokeMethod(
      QCoreApplication::instance(), [w = std::move(w), n = std::move(n), v = std::move(v), edits] {
        if (live) live->take(w, n, v, edits);
      },
      Qt::QueuedConnection);
}

int launch(rust::Str input) {
  const auto o = QJsonDocument::fromJson(QByteArray(input.data(), qsizetype(input.size()))).object();
  // Mistakes in QML belong where the program's own go, not only in the journal.
  if (!qEnvironmentVariableIsSet("QT_FORCE_STDERR_LOGGING"))
    qputenv("QT_FORCE_STDERR_LOGGING", "1");
  // Rust gets the user's words; Qt only needs a name. It keeps both for as long as it runs.
  static QByteArray program = o["id"].toString().toUtf8();
  static int argc = 1;
  static char *argv[] = {program.data(), nullptr};
  // Some drivers offer 16 bits first, and dark gradients fall into steps.
  auto format = QSurfaceFormat::defaultFormat();
  format.setRedBufferSize(8);
  format.setGreenBufferSize(8);
  format.setBlueBufferSize(8);
  format.setDepthBufferSize(24);
  format.setStencilBufferSize(8);
  QSurfaceFormat::setDefaultFormat(format);
  QGuiApplication app(argc, argv);
  app.setApplicationName(o["id"].toString());
  app.setApplicationDisplayName(o["title"].toString());
  app.setDesktopFileName(o["id"].toString());
  for (QDirIterator it(":/", {"*.ttf", "*.otf"}, QDir::Files, QDirIterator::Subdirectories); it.hasNext();)
    QFontDatabase::addApplicationFont(it.next());
  const auto icon = o["icon"].toString();
  if (!icon.isEmpty())
    app.setWindowIcon(QIcon(":/" + icon));

  {
    const QMutexLocker held(&gate);
    open = true;
  }
  const auto shut = qScopeGuard([] {
    const QMutexLocker held(&gate);
    open = false;
    snapshots.clear();
  });
  int code = 1;
  {
    Rt native;
    live = &native;
    for (const auto &first : o["first"].toArray()) {
      const auto f = first.toArray();
      native.take(f[0].toString(), f[1].toString(), f[2].toString().toUtf8());
    }
    if (!rt::ready())
      return 1;
#if QT_VERSION < QT_VERSION_CHECK(6, 10, 0)
    std::unique_ptr<QTemporaryDir> currentTree;
#endif
    QQmlApplicationEngine engine;
    native.engine = &engine;
    QJSEngine::setObjectOwnership(&native, QJSEngine::CppOwnership);
    qmlRegisterSingletonInstance("Rt", 1, 0, "Rt", &native);
    // The `qml` folder beside the others it may import from.
    const auto folder = o["folder"].toString(), around = QFileInfo(folder).path();
    const auto main = folder.isEmpty() ? QUrl("qrc:/qml/Main.qml") : QUrl::fromLocalFile(folder + "/Main.qml");
    const auto window = [&engine] {
      return engine.rootObjects().isEmpty() ? nullptr : qobject_cast<QQuickWindow *>(engine.rootObjects().last());
    };
    const auto script = o["script"].toString().split('\n', Qt::SkipEmptyParts);
    if (!script.isEmpty()) {
      // Each window owns its hand. A successful reload replaces them together.
      QObject::connect(&engine, &QQmlApplicationEngine::objectCreated, &engine, [&engine](QObject *object) {
        if (auto w = qobject_cast<QQuickWindow *>(object))
          engine.rootContext()->setContextProperty("hand", new Hand(w));
      });
    }
    engine.load(main);
    if (engine.rootObjects().isEmpty() && folder.isEmpty())
      return 1;

    // While it is being written: what is saved is what is shown.
    QFileSystemWatcher watch;
    QTimer settle;
    if (!folder.isEmpty()) {
      const auto look = [&watch, around] {
        for (QDirIterator it(around, QDir::AllEntries | QDir::NoDotAndDotDot, QDirIterator::Subdirectories | QDirIterator::FollowSymlinks); it.hasNext();)
          watch.addPath(it.next());
      };
      look();
      settle.setSingleShot(true);
      settle.setInterval(80); // editors write in several steps
      QObject::connect(&watch, &QFileSystemWatcher::fileChanged, &settle, qOverload<>(&QTimer::start));
      QObject::connect(&watch, &QFileSystemWatcher::directoryChanged, &settle, qOverload<>(&QTimer::start));
      QObject::connect(&settle, &QTimer::timeout, &engine, [&, look] {
        look();
        const auto old = engine.rootObjects();
        const auto was = window();
        const auto place = was ? was->geometry() : QRect();
        engine.clearComponentCache();
#if QT_VERSION < QT_VERSION_CHECK(6, 10, 0)
        // These versions retain components still used by the live window
        // even after clearComponentCache(). Give the entire source tree
        // fresh URLs so relative imports also pick up edits. No file copies.
        auto nextTree = std::make_unique<QTemporaryDir>();
        const auto alias = nextTree->filePath("app");
        if (!nextTree->isValid() || !QFile::link(around, alias)) {
          qWarning() << "Rt: cannot create a temporary link for" << around;
          return;
        }
        engine.load(QUrl::fromLocalFile(alias + "/qml/Main.qml"));
#else
        engine.load(main);
#endif
        if (engine.rootObjects().size() == old.size())
          return; // it has a mistake: keep what worked
        if (was && !window()) {
          qWarning() << "Rt: expected a Window in" << main;
          delete engine.rootObjects().last();
          return;
        }
        if (window() && place.isValid())
          window()->setGeometry(place);
        for (auto gone : old)
          delete gone;
#if QT_VERSION < QT_VERSION_CHECK(6, 10, 0)
        currentTree = std::move(nextTree);
#endif
        qInfo() << "Rt: loaded again";
      });
    }

    // For tests: lines of script in the window, one after another, then a
    // picture of it.
    int wait = o["wait"].toInt(1500);
    const auto shot = o["shot"].toString();
    for (int i = 0, at = wait / 2; i < script.size(); ++i, at += o["step"].toInt()) {
      // Precise: from 20 s on, other timers go by whole seconds and lines run together.
      QTimer::singleShot(at, Qt::PreciseTimer, &engine, [&engine, window, line = script[i]] {
        if (!window())
          return;
        QQmlExpression e(engine.contextForObject(window()), window(), line);
        e.evaluate();
        if (e.hasError())
          qCritical() << e.error();
      });
      wait += i ? o["step"].toInt() : 0;
    }
    if (!shot.isEmpty())
      QTimer::singleShot(wait, Qt::PreciseTimer, &engine, [window, shot] {
        const bool good = window() && window()->grabWindow().save(shot, "PNG");
        if (!good)
          qCritical() << "Could not save" << shot;
        QCoreApplication::exit(good ? 0 : 1);
      });
    code = app.exec();
    live = nullptr;
  }
  return code;
}
}
