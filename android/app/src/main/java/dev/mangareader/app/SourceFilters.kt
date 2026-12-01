package dev.mangareader.app

import eu.kanade.tachiyomi.animesource.model.AnimeFilter
import eu.kanade.tachiyomi.source.model.Filter
import org.json.JSONArray
import org.json.JSONObject

/**
 * A source's filters as a plain list for the app, and back. The app sends the
 * list in the same order with new states; they are set on a fresh copy of the
 * source's own filters, matched by position and type.
 */
object SourceFilters {
    fun toJson(list: List<Filter<*>>): String = JSONArray(list.map(::node)).toString()

    fun apply(list: List<Filter<*>>, json: String) {
        val arr = runCatching { JSONArray(json) }.getOrNull() ?: return
        list.forEachIndexed { i, f -> arr.optJSONObject(i)?.let { set(f, it) } }
    }

    private fun head(type: String, name: String) = JSONObject().put("type", type).put("name", name)

    private fun node(f: Filter<*>): JSONObject = when (f) {
        is Filter.Header -> head("header", f.name)
        is Filter.Separator -> head("separator", f.name)
        is Filter.Text -> head("text", f.name).put("state", f.state)
        is Filter.CheckBox -> head("checkbox", f.name).put("state", f.state)
        is Filter.TriState -> head("tristate", f.name).put("state", f.state)
        is Filter.Select<*> -> head("select", f.name)
            .put("values", JSONArray(f.values.map { it.toString() }))
            .put("state", f.state)
        is Filter.Sort -> head("sort", f.name)
            .put("values", JSONArray(f.values.toList()))
            .put("index", f.state?.index ?: JSONObject.NULL)
            .put("ascending", f.state?.ascending ?: false)
        is Filter.Group<*> -> head("group", f.name)
            .put("filters", JSONArray(f.state.filterIsInstance<Filter<*>>().map(::node)))
    }

    private fun set(f: Filter<*>, o: JSONObject) {
        when (f) {
            is Filter.Text -> if (o.optString("type") == "text") f.state = o.optString("state")
            is Filter.CheckBox -> if (o.optString("type") == "checkbox") f.state = o.optBoolean("state")
            is Filter.TriState -> if (o.optString("type") == "tristate") f.state = o.optInt("state").coerceIn(0, 2)
            is Filter.Select<*> -> if (o.optString("type") == "select" && f.values.isNotEmpty()) {
                f.state = o.optInt("state").coerceIn(0, f.values.size - 1)
            }
            is Filter.Sort -> if (o.optString("type") == "sort") {
                f.state = if (o.isNull("index")) null else Filter.Sort.Selection(o.optInt("index"), o.optBoolean("ascending"))
            }
            is Filter.Group<*> -> if (o.optString("type") == "group") {
                val kids = o.optJSONArray("filters") ?: return
                f.state.forEachIndexed { j, c -> if (c is Filter<*>) kids.optJSONObject(j)?.let { set(c, it) } }
            }
            else -> {}
        }
    }

    // ---- The same for anime sources ----

    fun animeToJson(list: List<AnimeFilter<*>>): String = JSONArray(list.map(::animeNode)).toString()

    fun animeApply(list: List<AnimeFilter<*>>, json: String) {
        val arr = runCatching { JSONArray(json) }.getOrNull() ?: return
        list.forEachIndexed { i, f -> arr.optJSONObject(i)?.let { animeSet(f, it) } }
    }

    private fun animeNode(f: AnimeFilter<*>): JSONObject = when (f) {
        is AnimeFilter.Header -> head("header", f.name)
        is AnimeFilter.Separator -> head("separator", f.name)
        is AnimeFilter.Text -> head("text", f.name).put("state", f.state)
        is AnimeFilter.CheckBox -> head("checkbox", f.name).put("state", f.state)
        is AnimeFilter.TriState -> head("tristate", f.name).put("state", f.state)
        is AnimeFilter.Select<*> -> head("select", f.name)
            .put("values", JSONArray(f.values.map { it.toString() }))
            .put("state", f.state)
        is AnimeFilter.Sort -> head("sort", f.name)
            .put("values", JSONArray(f.values.toList()))
            .put("index", f.state?.index ?: JSONObject.NULL)
            .put("ascending", f.state?.ascending ?: false)
        is AnimeFilter.Group<*> -> head("group", f.name)
            .put("filters", JSONArray(f.state.filterIsInstance<AnimeFilter<*>>().map(::animeNode)))
    }

    private fun animeSet(f: AnimeFilter<*>, o: JSONObject) {
        when (f) {
            is AnimeFilter.Text -> if (o.optString("type") == "text") f.state = o.optString("state")
            is AnimeFilter.CheckBox -> if (o.optString("type") == "checkbox") f.state = o.optBoolean("state")
            is AnimeFilter.TriState -> if (o.optString("type") == "tristate") f.state = o.optInt("state").coerceIn(0, 2)
            is AnimeFilter.Select<*> -> if (o.optString("type") == "select" && f.values.isNotEmpty()) {
                f.state = o.optInt("state").coerceIn(0, f.values.size - 1)
            }
            is AnimeFilter.Sort -> if (o.optString("type") == "sort") {
                f.state = if (o.isNull("index")) null else AnimeFilter.Sort.Selection(o.optInt("index"), o.optBoolean("ascending"))
            }
            is AnimeFilter.Group<*> -> if (o.optString("type") == "group") {
                val kids = o.optJSONArray("filters") ?: return
                f.state.forEachIndexed { j, c -> if (c is AnimeFilter<*>) kids.optJSONObject(j)?.let { animeSet(c, it) } }
            }
            else -> {}
        }
    }
}
