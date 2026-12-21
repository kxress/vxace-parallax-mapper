#==============================================================================
# VX Ace Parallax Mapper: passage of the placed tiles
#------------------------------------------------------------------------------
# Paste this script below Materials, once per project.
#
# The images the editor draws from the placed tiles only show the tiles. This
# script makes them block the player too, as if they were painted on the map.
# When you save, the editor writes which tiles cover each cell into
# Data/ParallaxNNN.rvdata2. Here those tiles go on top of the map's own tiles,
# so passage, ladders, bushes, counters, damage floors and terrain tags follow
# the tileset's settings for them. In a cell where the placed tiles all have
# the star, or there are none, the map's tiles decide as usual.
#==============================================================================

module ParallaxMapper
  @cells = {}

  # The tiles placed on map `map_id`, as a Table of the map's width and height
  # with the topmost tile of each cell at z 0 and 0 after a cell's last tile.
  # nil when the map has none.
  def self.cells(map_id)
    return @cells[map_id] if @cells.key?(map_id)
    file = sprintf('Data/Parallax%03d.rvdata2', map_id)
    @cells[map_id] = (load_data(file)['cells'] rescue nil)
  end
end

class Game_Map
  alias parallax_mapper_layered_tiles layered_tiles
  def layered_tiles(x, y)
    tiles = parallax_mapper_layered_tiles(x, y)
    cells = ParallaxMapper.cells(@map_id)
    return tiles unless cells && x >= 0 && y >= 0 && x < cells.xsize && y < cells.ysize
    placed = []
    cells.zsize.times do |z|
      id = cells[x, y, z]
      break if id == 0
      placed.push(id)
    end
    placed + tiles
  end
end
