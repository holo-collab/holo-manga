package dev.mangareader.app

import eu.kanade.tachiyomi.source.model.Filter
import org.json.JSONArray
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** A source's filters go to the app as a list and come back with new states. */
class SourceFiltersTest {
    private class Status : Filter.Select<String>("Status", arrayOf("Any", "Ongoing", "Completed"))
    private class Order : Filter.Sort("Order", arrayOf("Popular", "Latest"), Selection(0, false))
    private class Author : Filter.Text("Author")
    private class Free : Filter.CheckBox("Only free")
    private class Genre(name: String) : Filter.TriState(name)
    private class Genres : Filter.Group<Genre>("Genres", listOf(Genre("Action"), Genre("Romance")))

    private fun fresh(): List<Filter<*>> = listOf(Filter.Header("Pick"), Status(), Order(), Author(), Free(), Genres())

    @Test
    fun the_list_names_every_filter_with_its_state() {
        val arr = JSONArray(SourceFilters.toJson(fresh()))
        assertEquals("header", arr.getJSONObject(0).getString("type"))
        assertEquals("Completed", arr.getJSONObject(1).getJSONArray("values").getString(2))
        assertEquals(0, arr.getJSONObject(2).getInt("index"))
        assertEquals("Romance", arr.getJSONObject(5).getJSONArray("filters").getJSONObject(1).getString("name"))
    }

    @Test
    fun new_states_land_on_a_fresh_list() {
        val arr = JSONArray(SourceFilters.toJson(fresh()))
        arr.getJSONObject(1).put("state", 2)
        arr.getJSONObject(2).put("index", 1).put("ascending", true)
        arr.getJSONObject(3).put("state", "Oda")
        arr.getJSONObject(4).put("state", true)
        arr.getJSONObject(5).getJSONArray("filters").getJSONObject(1).put("state", 2)
        val list = fresh()
        SourceFilters.apply(list, arr.toString())
        assertEquals(2, (list[1] as Status).state)
        assertEquals(Filter.Sort.Selection(1, true), (list[2] as Order).state)
        assertEquals("Oda", (list[3] as Author).state)
        assertEquals(true, (list[4] as Free).state)
        assertEquals(2, (list[5] as Genres).state[1].state)
    }

    @Test
    fun no_order_picked_stays_empty() {
        val arr = JSONArray(SourceFilters.toJson(fresh()))
        arr.getJSONObject(2).put("index", org.json.JSONObject.NULL)
        val list = fresh()
        SourceFilters.apply(list, arr.toString())
        assertNull((list[2] as Order).state)
    }
}
