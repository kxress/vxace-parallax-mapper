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
# the star, or there are none, the map's tiles decide as usual. So they do
# under a passable tile that covers less than half of its cell, such as the
# empty corner of a tree. A placed tile that blocks every direction and is
# about halfway between two cells blocks both.
#==============================================================================

module ParallaxMapper
  # The tileset flags that matter to the player: blocked directions, star,
  # ladder, bush, counter, damage floor and terrain tag.
  NOTICED = 0xf1ff
  # Marks a tile ID in a cell the tile is only about halfway into.
  NEAR = 0x2000
  @files = {}

  def self.file(map_id)
    return @files[map_id] if @files.key?(map_id)
    name = sprintf('Data/Parallax%03d.rvdata2', map_id)
    @files[map_id] = (load_data(name) rescue {})
  end

  # The tiles placed on map `map_id`, as a Table of the map's width and height
  # with the topmost tile of each cell at z 0 and 0 after a cell's last tile.
  # nil when the map has none.
  def self.cells(map_id)
    file(map_id)['cells']
  end

  # The same with the tiles about halfway into each cell, for passage.
  def self.near(map_id)
    file(map_id)['near'] || cells(map_id)
  end

  # The IDs of the tiles on map `map_id` that cover less than half of their
  # cell.
  def self.sparse(map_id)
    file(map_id)['sparse'] || []
  end
end

class Game_Map
  # Only check_passage uses all_tiles. Other scripts often replace
  # check_passage itself.
  alias parallax_mapper_all_tiles all_tiles
  def all_tiles(x, y)
    @parallax_mapper_passage = true
    parallax_mapper_all_tiles(x, y)
  ensure
    @parallax_mapper_passage = false
  end

  alias parallax_mapper_layered_tiles layered_tiles
  def layered_tiles(x, y)
    tiles = parallax_mapper_layered_tiles(x, y)
    passage = @parallax_mapper_passage
    cells = passage ? ParallaxMapper.near(@map_id) : ParallaxMapper.cells(@map_id)
    return tiles unless cells && x >= 0 && y >= 0 && x < cells.xsize && y < cells.ysize
    sparse = ParallaxMapper.sparse(@map_id)
    placed = []
    cells.zsize.times do |z|
      id = cells[x, y, z]
      break if id == 0
      if id & ParallaxMapper::NEAR != 0
        id -= ParallaxMapper::NEAR
        placed.push(id) if tileset.flags[id] & 0x1f == 0xf
        next
      end
      next if sparse.include?(id) && tileset.flags[id] & ParallaxMapper::NOTICED == 0
      placed.push(id)
    end
    placed + tiles
  end
end
