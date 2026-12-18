//! Apache-2.0 and MIT provenance `NOTICE` and `LICENSE-MHR.txt` emission for
//! generated character mods.

use std::fs;
use std::path::Path;

use crate::mhr::MhrPack;

/// Standard Apache License, Version 2.0 text embedded directly so every
/// generated character mod ALWAYS ships `LICENSE-MHR.txt` even when no external
/// license path is passed on the CLI.
pub const APACHE_2_0_LICENSE: &str = "\
                                 Apache License
                           Version 2.0, January 2004
                        http://www.apache.org/licenses/

   TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

   1. Definitions.

      \"License\" shall mean the terms and conditions for use, reproduction,
      and distribution as defined by Sections 1 through 9 of this document.

      \"Licensor\" shall mean the copyright owner or entity authorized by
      the copyright owner that is granting the License.

      \"Legal Entity\" shall mean the union of the acting entity and all
      other entities that control, are controlled by, or are under common
      control with that entity. For the purposes of this definition,
      \"control\" means (i) the power, direct or indirect, to cause the
      direction or management of such entity, whether by contract or
      otherwise, or (ii) ownership of fifty percent (50%) or more of the
      outstanding shares, or (iii) beneficial ownership of such entity.

      \"You\" (or \"Your\") shall mean an individual or Legal Entity
      exercising permissions granted by this License.

      \"Source\" form shall mean the preferred form for making modifications,
      including but not limited to software source code, documentation
      source, and configuration files.

      \"Object\" form shall mean any form resulting from mechanical
      transformation or translation of a Source form, including but
      not limited to compiled object code, generated documentation,
      and conversions to other media types.

      \"Work\" shall mean the work of authorship, whether in Source or
      Object form, made available under the License, as indicated by a
      copyright notice that is included in or attached to the work.

      \"Derivative Works\" shall mean any work, whether in Source or Object
      form, that is based on (or derived from) the Work and for which the
      editorial revisions, annotations, elaborations, or other modifications
      represent, as a whole, an original work of authorship.

      \"Contribution\" shall mean any work of authorship, including
      the original version of the Work and any modifications or additions
      to that Work or Derivative Works thereof, that is intentionally
      submitted to Licensor for inclusion in the Work by the copyright owner.

      \"Contributor\" shall mean Licensor and any individual or Legal Entity
      on behalf of whom a Contribution has been received by Licensor and
      subsequently incorporated within the Work.

   2. Grant of Copyright License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      copyright license to reproduce, prepare Derivative Works of,
      publicly display, publicly perform, sublicense, and distribute the
      Work and such Derivative Works in Source or Object form.

   3. Grant of Patent License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      patent license to make, have made, use, offer to sell, sell, import,
      and otherwise transfer the Work.

   4. Redistribution. You may reproduce and distribute copies of the
      Work or Derivative Works thereof in any medium, with or without
      modifications, and in Source or Object form, provided that You
      meet the following conditions:
      (a) You must give any other recipients of the Work or Derivative
          Works a copy of this License; and
      (b) You must cause any modified files to carry prominent notices
          stating that You changed the files; and
      (c) You must retain, in the Source form of any Derivative Works
          that You distribute, all copyright, patent, trademark, and
          attribution notices from the Source form of the Work; and
      (d) If the Work includes a \"NOTICE\" text file as part of its
          distribution, then any Derivative Works that You distribute must
          include a readable copy of the attribution notices contained
          within such NOTICE file.

   5. Submission of Contributions. Unless You explicitly state otherwise,
      any Contribution intentionally submitted for inclusion in the Work
      by You to the Licensor shall be under the terms and conditions of
      this License, without any additional terms or conditions.

   6. Trademarks. This License does not grant permission to use the trade
      names, trademarks, service marks, or product names of the Licensor.

   7. Disclaimer of Warranty. Unless required by applicable law or agreed
      to in writing, Licensor provides the Work on an \"AS IS\" BASIS,
      WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.

   8. Limitation of Liability. In no event and under no legal theory shall
      any Contributor be liable to You for damages arising out of this License.

   9. Accepting Warranty or Additional Liability. While redistributing
      the Work or Derivative Works thereof, You may choose to offer and
      charge a fee for acceptance of support, warranty, or indemnity.

   END OF TERMS AND CONDITIONS
";

/// Writes `NOTICE` and `LICENSE-MHR.txt` into `mod_dir` so every `kjk char gen`
/// and `kjk equip bind` output always satisfies Apache-2.0 attribution and
/// modification-notice requirements.
pub fn write_mod_notices(
    mod_dir: &Path,
    pack: &MhrPack,
    mhr_license_path: Option<&Path>,
    recipe_summary: &str,
) -> Result<(), String> {
    fs::create_dir_all(mod_dir).map_err(|e| format!("creating {}: {e}", mod_dir.display()))?;
    let license_dst = mod_dir.join("LICENSE-MHR.txt");
    if let Some(lic) = mhr_license_path
        && lic.exists()
    {
        fs::copy(lic, &license_dst)
            .map_err(|e| format!("copying {}: {e}", license_dst.display()))?;
    } else {
        odyssey_mdl::write_file_atomic(&license_dst, APACHE_2_0_LICENSE.as_bytes())?;
    }
    let notice = format!(
        "THIRD-PARTY SOFTWARE AND ASSET NOTICES\n\
         \n\
         1. Meta Momentum Human Rig (MHR) ({version})\n\
            Source: https://github.com/facebookresearch/MHR\n\
            License: Apache License, Version 2.0 (see LICENSE-MHR.txt)\n\
            Template topology (BLAKE3): {topo}\n\
            Input hashes (SHA-256):\n\
              lod1.npz = {lod1_sha}\n\
              rig.npz  = {rig_sha}\n\
            Input hashes (BLAKE3):\n\
              lod1.npz = {lod1_b3}\n\
              rig.npz  = {rig_b3}\n\
            Modifications: Evaluated parametrically by `kjk` (`crates/character_gen`),\n\
            extracted/fitted to Odyssey skeleton, UVs repacked, and re-skinned to\n\
            KOTOR bones ({recipe_summary}).\n\
         \n\
         2. Humanoit Skin Micro-Detail Generator (used at runtime by `kjk` skin_micro.rs)\n\
            Source: https://github.com/azakhary/humanoit (scripts/skin/micro.mjs)\n\
            License: MIT License\n",
        version = pack.mhr_version,
        topo = pack.topology_blake3,
        lod1_sha = pack.lod1_sha256,
        rig_sha = pack.rig_sha256,
        lod1_b3 = pack.lod1_blake3,
        rig_b3 = pack.rig_blake3,
    );
    odyssey_mdl::write_file_atomic(&mod_dir.join("NOTICE"), notice.as_bytes())
}
