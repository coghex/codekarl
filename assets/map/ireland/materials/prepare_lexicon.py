"""Extract the GSI bedrock lexicon rows referenced by the clipped bedrock map."""

from __future__ import annotations

import argparse
from pathlib import Path

import pyogrio

HERE = Path(__file__).resolve().parent


def prepare(source: Path) -> None:
    """Keep the published code and two lithology descriptions for mapped formations."""
    mapped = pyogrio.read_dataframe(
        HERE / "src/bedrock.gpkg", columns=["NEWCODE"], read_geometry=False
    )
    lexicon = pyogrio.read_dataframe(
        source, columns=["NEW_CODE", "ROCKTYPE", "LITHLEGEND"], read_geometry=False
    )
    relevant = lexicon[lexicon["NEW_CODE"].isin(set(mapped["NEWCODE"].dropna()))]
    output = HERE / "src/bedrock_lexicon.gpkg"
    if output.exists():
        output.unlink()
    pyogrio.write_dataframe(relevant, output, driver="GPKG", layer="bedrock_lexicon")
    print(f"bedrock lexicon: {len(relevant)} records -> {output}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    prepare(parser.parse_args().source)
